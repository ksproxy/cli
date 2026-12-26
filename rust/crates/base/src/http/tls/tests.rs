mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use super::*;
use crate::js;
use rustls::ServerConfig;
use rustls::pki_types::PrivateKeyDer;
use rustls::pki_types::pem::PemObject;
use rustls::sign::{CertifiedKey, SingleCertAndKey};
use serde_json::Value;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

/// What Node says to each case: tests/data/make-tls-cases.mjs.
fn recorded() -> Value {
    js::parse(include_str!("../../../tests/data/tls-cases.json")).unwrap()
}

/// Random chains and CA lists (`KSP_TLS_CASES` names them, see the generator): Rust takes none that Node refuses.
#[tokio::test]
async fn no_random_chain_is_taken_that_node_refuses() {
    let Ok(file) = std::env::var("KSP_TLS_CASES") else {
        return;
    };
    let all = js::parse(&std::fs::read_to_string(file).unwrap()).unwrap();
    let (mut wider, mut both, mut narrower) = (Vec::new(), 0, 0);
    for case in all["cases"].as_array().unwrap() {
        let (node, got) = (case["node"].as_str().unwrap(), verdict(&all, case).await);
        match (got == "ok", node == "ok") {
            (true, false) => wider.push(format!("{case}: Rust takes it")),
            (true, true) => both += 1,
            (false, true) => narrower += 1,
            (false, false) => {}
        }
    }
    eprintln!(
        "taken by both: {both}, by Node alone: {narrower}, by Rust alone: {}",
        wider.len()
    );
    assert!(wider.is_empty(), "{:#?}", &wider[..wider.len().min(10)]);
}

fn certificate(all: &Value, name: &str) -> CertificateDer<'static> {
    let pem = all["certificates"][name]["pem"].as_str().unwrap();
    CertificateDer::from_pem_slice(pem.as_bytes()).unwrap()
}

fn names(list: &Value) -> Vec<&str> {
    list.as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect()
}

/// A server that shows these certificates and says one word. `None` when the library cannot serve with them.
async fn server(all: &Value, shown: &[&str]) -> Option<(u16, tokio::task::JoinHandle<()>)> {
    let chain = shown.iter().map(|name| certificate(all, name)).collect();
    let key = all["certificates"][shown[0]]["key"].as_str().unwrap();
    let key = PrivateKeyDer::from_pem_slice(key.as_bytes()).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth();
    // Not `with_single_cert`, which refuses to serve the odd ones.
    let key = config.crypto_provider().key_provider.load_private_key(key).ok()?;
    let shown = Arc::new(SingleCertAndKey::from(CertifiedKey::new(chain, key)));
    let config = config.with_cert_resolver(shown);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        if let Ok(mut tls) = TlsAcceptor::from(Arc::new(config)).accept(socket).await {
            let _ = tls.write_all(b"hi").await;
            let _ = tls.flush().await;
            // Closes without the TLS goodbye, as some servers do.
            drop(tls);
        }
    });
    Some((port, task))
}

/// "ok", or the code of the failure.
async fn verdict(all: &Value, case: &Value) -> String {
    let Some((port, task)) = server(all, &names(&case["shown"])).await else {
        return "no server".into();
    };
    let cas: Vec<_> = names(&case["extra"])
        .iter()
        .map(|name| certificate(all, name))
        .collect();
    let socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let said = match connect_with(Box::new(socket), case["host"].as_str().unwrap(), &cas, &[]).await {
        Ok(mut stream) => {
            let mut text = String::new();
            stream.read_to_string(&mut text).await.unwrap();
            assert_eq!(text, "hi");
            "ok".to_owned()
        }
        Err(error) => tcp::code_of(&error).map_or_else(|| error.to_string(), str::to_owned),
    };
    task.abort();
    said
}

/// The cases in which Rust refuses what Node takes, or gives another code: each is in DIFFERENCES.md.
const STRICTER: [(&str, &str); 9] = [
    (
        "a middle with a serial number of 40 bytes that may not sign",
        "UNABLE_TO_VERIFY_LEAF_SIGNATURE",
    ),
    (
        "a middle with a serial number of 40 bytes",
        "UNABLE_TO_VERIFY_LEAF_SIGNATURE",
    ),
    ("two CAs of one name, a leaf under the good one", "INVALID_PURPOSE"),
    ("two CAs of one name, the good one second", "INVALID_PURPOSE"),
    ("two middles of one name, the good one first", "UNSPECIFIED"),
    ("only a common name", "ERR_TLS_CERT_ALTNAME_INVALID"),
    ("a part of a label as star", "ERR_TLS_CERT_ALTNAME_INVALID"),
    ("an RSA key of 1024 bits", "no server"),
    ("a CA certificate as leaf under a root", "CA_CERTIFICATE_AS_LEAF"),
];

#[tokio::test]
async fn each_certificate_is_judged_as_node_judges_it_or_more_strictly() {
    let all = recorded();
    let mut odd = Vec::new();
    let mut count = 0;
    for case in all["cases"].as_array().unwrap() {
        count += 1;
        let name = case["name"].as_str().unwrap();
        let node = case["node"].as_str().unwrap();
        let want = STRICTER
            .iter()
            .find(|(known, _)| *known == name)
            .map_or(node, |(_, code)| code);
        let got = verdict(&all, case).await;
        if got != want {
            odd.push(format!("{name}: {got}, not {want}"));
        }
    }
    assert!(count >= 44);
    assert!(odd.is_empty(), "{odd:#?}");
}

#[tokio::test]
async fn a_name_that_cannot_be_one_of_a_server_is_refused_before_a_byte_is_sent() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socket = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
    let error = connect_with(Box::new(socket), "no name", &[], &[]).await.err().unwrap();
    assert_eq!(tcp::code_of(&error), Some("ERR_TLS_CERT_ALTNAME_INVALID"));
    let (mut server, _) = listener.accept().await.unwrap();
    let mut got = Vec::new();
    server.read_to_end(&mut got).await.unwrap();
    assert!(got.is_empty());
}

#[tokio::test]
async fn a_server_that_does_not_speak_tls_is_an_error_and_nothing_is_sent_in_the_clear() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socket = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
    let serve = async {
        let (mut server, _) = listener.accept().await.unwrap();
        server.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").await.unwrap();
        let mut got = Vec::new();
        let _ = server.read_to_end(&mut got).await;
        got
    };
    let (connected, got) = tokio::join!(connect_with(Box::new(socket), "web1.example.com", &[], &[]), serve);
    assert!(connected.is_err());
    // A TLS record of the handshake, then perhaps an alert.
    assert_eq!(got.first(), Some(&22));
}

#[tokio::test]
async fn a_stream_that_is_dropped_closes_its_connection() {
    let all = recorded();
    let chain = vec![certificate(&all, "own-ca")];
    let key = all["certificates"]["own-ca"]["key"].as_str().unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain.clone(), PrivateKeyDer::from_pem_slice(key.as_bytes()).unwrap())
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socket = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
    let serve = async {
        let (server, _) = listener.accept().await.unwrap();
        let mut tls = TlsAcceptor::from(Arc::new(config)).accept(server).await.unwrap();
        let mut got = Vec::new();
        // Ends only when the client closed.
        let _ = tls.read_to_end(&mut got).await;
    };
    let client = async {
        let stream = connect_with(Box::new(socket), "web1.example.com", &chain, &[])
            .await
            .unwrap();
        drop(stream);
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), async { tokio::join!(client, serve) })
        .await
        .unwrap();
}

#[test]
fn the_extra_cas_are_set_once_and_each_must_be_a_certificate() {
    assert_eq!(
        add_extra_cas(&["nothing"]),
        Err("a certificate cannot be read".to_owned())
    );
    let pem = recorded()["certificates"]["root"]["pem"].as_str().unwrap().to_owned();
    trust_the_test_root();
    assert_eq!(
        add_extra_cas(&[pem.as_str()]),
        Err("extra CAs were already set".to_owned())
    );
}

// The connections and the bundle of psql and mysql read the file of NODE_EXTRA_CA_CERTS by one reader, which takes what
// Node takes (tests/certificates/make-extra.mjs).
#[test]
fn the_connections_take_of_node_extra_ca_certs_what_node_takes() {
    let cases = crate::js::parse(include_str!("../../../tests/certificates/extra.json")).unwrap();
    let file = std::env::temp_dir().join(format!("ksp-tls-extra-{}.pem", tmp_names::tag()));
    let env = crate::Env::from([("NODE_EXTRA_CA_CERTS".into(), file.display().to_string())]);
    let mut different = Vec::new();
    for case in cases.as_array().unwrap() {
        std::fs::write(&file, case["text"].as_str().unwrap()).unwrap();
        let got = super::from_environment(&env).len();
        let want = case["got"].as_array().unwrap().len();
        if got != want {
            different.push(format!("{}: Node {want} Rust {got}", case["name"]));
        }
    }
    std::fs::remove_file(file).unwrap();
    assert!(different.is_empty(), "{different:#?}");
}

// The connections of the relay of src/kinds/engines/relay.js (`connector`).

fn pem(all: &Value, name: &str) -> String {
    all["certificates"][name]["pem"].as_str().unwrap().to_owned()
}

/// `verdict` through `connect_relay`.
async fn relayed(all: &Value, shown: &[&str], host: &str, roots: RelayRoots<'_>) -> String {
    let Some((port, task)) = server(all, shown).await else {
        return "no server".into();
    };
    let socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let said = match connect_relay(Box::new(socket), host, roots).await {
        Ok(mut stream) => {
            let mut text = String::new();
            stream.read_to_string(&mut text).await.unwrap();
            assert_eq!(text, "hi");
            "ok".to_owned()
        }
        Err(error) => tcp::code_of(&error).map_or_else(|| error.to_string(), str::to_owned),
    };
    task.abort();
    said
}

// The roots of `Only` are all there is, so each recorded case gets with it what Node says with the CAs of the case: no
// chain of the cases ends at a built-in root.
#[tokio::test]
async fn with_the_cas_of_a_file_each_certificate_is_judged_as_node_judges_it_or_more_strictly() {
    let all = recorded();
    // The test root as an extra CA of the process: the CAs of a file alone do not take it.
    trust_the_test_root();
    let mut odd = Vec::new();
    for case in all["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let node = case["node"].as_str().unwrap();
        let want = STRICTER
            .iter()
            .find(|(known, _)| *known == name)
            .map_or(node, |(_, code)| code);
        let file: String = names(&case["extra"]).iter().map(|one| pem(&all, one)).collect();
        let host = case["host"].as_str().unwrap();
        let got = relayed(&all, &names(&case["shown"]), host, RelayRoots::Only(&file)).await;
        if got != want {
            odd.push(format!("{name}: {got}, not {want}"));
        }
    }
    assert!(odd.is_empty(), "{odd:#?}");
}

#[tokio::test]
async fn without_a_file_the_relay_takes_the_extra_cas_of_the_process() {
    let all = recorded();
    trust_the_test_root();
    let host = "web1.example.com";
    let got = relayed(&all, &["direct"], host, RelayRoots::DefaultAndSystem).await;
    assert_eq!(got, "ok");
    let other = relayed(&all, &["direct"], "web2.example.com", RelayRoots::DefaultAndSystem).await;
    assert_eq!(other, "ERR_TLS_CERT_ALTNAME_INVALID");
    let own = relayed(&all, &["own-leaf"], host, RelayRoots::DefaultAndSystem).await;
    assert_eq!(own, "DEPTH_ZERO_SELF_SIGNED_CERT");
}

#[tokio::test]
async fn an_unchecked_relay_takes_any_chain_and_name() {
    let all = recorded();
    for (shown, host) in [
        ("own-leaf", "web1.example.com"),
        ("past", "web1.example.com"),
        ("direct", "web2.example.com"),
        ("direct", "192.0.2.7"),
        ("direct", "no name"),
    ] {
        let got = relayed(&all, &[shown], host, RelayRoots::Unchecked).await;
        assert_eq!(got, "ok", "{shown} for {host}");
    }
}

// The signatures of the handshake are still checked: a server without the key of its certificate is refused.
#[tokio::test]
async fn an_unchecked_relay_refuses_a_server_without_the_key_of_its_certificate() {
    let mut all = recorded();
    all["certificates"]["direct"]["key"] = all["certificates"]["own-leaf"]["key"].clone();
    let got = relayed(&all, &["direct"], "web1.example.com", RelayRoots::Unchecked).await;
    assert_ne!(got, "ok");
}

#[tokio::test]
async fn a_relay_names_a_server_that_answers_no_tls() {
    for answer in [&b"HTTP/1.1 400 Bad Request\r\n\r\n"[..], b"J\0\0\0\x0a8.0.0\0"] {
        for roots in [RelayRoots::Unchecked, RelayRoots::DefaultAndSystem] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let socket = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
            let serve = async {
                let (mut server, _) = listener.accept().await.unwrap();
                server.write_all(answer).await.unwrap();
                let mut got = Vec::new();
                let _ = server.read_to_end(&mut got).await;
            };
            let (connected, ()) = tokio::join!(connect_relay(Box::new(socket), "web1.example.com", roots), serve);
            let code = tcp::code_of(&connected.err().unwrap());
            assert_eq!(code, Some("ERR_SSL_WRONG_VERSION_NUMBER"));
        }
    }
    // One that only closes is not one of those.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socket = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
    let serve = async { drop(listener.accept().await.unwrap()) };
    let (connected, ()) = tokio::join!(
        connect_relay(Box::new(socket), "web1.example.com", RelayRoots::Unchecked),
        serve
    );
    assert_ne!(
        tcp::code_of(&connected.err().unwrap()),
        Some("ERR_SSL_WRONG_VERSION_NUMBER")
    );
}

/// A server of Node with the certificate and key of `unchecked/NAME.pem`, of the one TLS version `version`: the odd ones
/// cannot be served by the library here. Its port; it ends when the returned process is dropped.
async fn node_server(name: &str, version: &str, sigalgs: &str) -> (u16, tokio::process::Child) {
    let script = "const fs=require('fs');const all=fs.readFileSync(process.argv[1]);\
        const s=require('tls').createServer({cert:all,key:all,minVersion:process.argv[2],maxVersion:process.argv[2],\
        ciphers:'DEFAULT@SECLEVEL=0',...(process.argv[3]?{sigalgs:process.argv[3]}:{})},c=>{c.on('error',()=>{});c.end('hi')});\
        s.listen(0,'127.0.0.1',()=>console.log(s.address().port));";
    let file = format!("{}/src/http/tls/unchecked/{name}.pem", env!("CARGO_MANIFEST_DIR"));
    #[allow(clippy::disallowed_methods)] // a stand-in of the test, with the environment of the test
    let mut child = tokio::process::Command::new("node")
        .args(["-e", script, &file, version, sigalgs])
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("node");
    let mut lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
    let port = lines.next_line().await.unwrap().expect("the port");
    (port.parse().unwrap(), child)
}

/// "ok", or why the unchecked relay does not connect.
async fn unchecked(name: &str, version: &str, sigalgs: &str) -> String {
    let (port, _server) = node_server(name, version, sigalgs).await;
    let socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    match connect_relay(Box::new(socket), "db1.example.com", RelayRoots::Unchecked).await {
        Ok(mut stream) => {
            let mut said = Vec::new();
            stream.read_to_end(&mut said).await.unwrap();
            assert_eq!(said, b"hi");
            "ok".into()
        }
        Err(error) => error.to_string(),
    }
}

/// Node (`rejectUnauthorized: false`, 22 and 24) connects in each of these.
#[tokio::test]
async fn an_unchecked_relay_takes_a_certificate_that_the_library_cannot_read() {
    for name in ["v1", "odd"] {
        for version in ["TLSv1.2", "TLSv1.3"] {
            assert_eq!(unchecked(name, version, "").await, "ok", "{name} {version}");
        }
    }
}

/// An RSA key of 1024 bits: the library has no check of its RSA-PSS signature (rust/DIFFERENCES.md). A server of TLS 1.2
/// that signs with PKCS#1 v1.5, as one that knows no PSS does, connects.
#[tokio::test]
async fn an_unchecked_relay_takes_a_short_rsa_key_that_signs_without_pss() {
    for sigalgs in ["RSA+SHA256", "RSA+SHA512"] {
        assert_eq!(unchecked("small", "TLSv1.2", sigalgs).await, "ok", "{sigalgs}");
    }
    for version in ["TLSv1.2", "TLSv1.3"] {
        assert_ne!(unchecked("small", version, "").await, "ok", "{version}");
    }
}
