//! A trial of TLS with rustls, and of decoders in plain Rust. Each command prints one line of JSON.
//!   tls connect ring|aws HOST:PORT NAME CA-FILE|- [own]   connects, and checks the certificate for NAME
//!   tls server ring|aws CERT-FILE KEY-FILE           whether a listener could use the two files
//!   tls offers ring|aws                              what the client offers
//!   tls roots                                        subject and key of each built-in CA
//!   tls decode br|zstd|gzip|deflate FILE MAX         decodes at most MAX bytes
mod decode;
mod own;

use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, pem::PemObject};
use rustls::{ClientConfig, ClientConnection, RootCertStore, ServerConfig, StreamOwned};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::Duration;

type Failure = Box<dyn std::error::Error>;

fn provider(name: &str) -> Arc<CryptoProvider> {
    Arc::new(match name {
        // Deprecated since 0.23.48, as it has no post-quantum key exchange.
        #[cfg(feature = "ring")]
        #[allow(deprecated)]
        "ring" => rustls::crypto::ring::default_provider(),
        #[cfg(feature = "aws")]
        "aws" => rustls::crypto::aws_lc_rs::default_provider(),
        _ => panic!("no such crypto part"),
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn connect(which: &str, address: &str, name: &str, ca: &str, own: bool) -> Result<Value, Failure> {
    let mut roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let mut extra = Vec::new();
    if ca != "-" {
        for cert in CertificateDer::pem_file_iter(ca)? {
            let cert = cert?;
            roots.add(cert.clone()).map_err(|e| format!("the CA file: {e}"))?;
            extra.push(cert);
        }
    }
    let provider = provider(which);
    let builder = ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions()?;
    let mut config = if own {
        let verifier = own::OwnCertificates::new(roots, extra, provider)?;
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth()
    } else {
        builder.with_root_certificates(roots).with_no_client_auth()
    };
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let name = ServerName::try_from(name.to_owned())?;
    let tcp = std::net::TcpStream::connect(address)?;
    tcp.set_read_timeout(Some(Duration::from_secs(4)))?;
    let mut tls = StreamOwned::new(ClientConnection::new(Arc::new(config), name)?, tcp);
    while tls.conn.is_handshaking() {
        tls.conn.complete_io(&mut tls.sock)?;
    }
    let mut said = json!({
        "ok": true,
        "version": tls.conn.protocol_version().map(|v| format!("{v:?}")),
        "cipher": tls.conn.negotiated_cipher_suite().map(|c| format!("{:?}", c.suite())),
        "group": tls.conn.negotiated_key_exchange_group().map(|g| format!("{:?}", g.name())),
    });
    tls.write_all(b"GET / HTTP/1.0\r\n\r\n")?;
    let mut body = Vec::new();
    said["end"] = match tls.read_to_end(&mut body) {
        Ok(_) => json!("closed"),
        Err(e) => json!(e.kind().to_string()),
    };
    said["bytes"] = json!(body.len());
    Ok(said)
}

fn server(which: &str, cert: &str, key: &str) -> Result<Value, Failure> {
    let certs = CertificateDer::pem_file_iter(cert)?.collect::<Result<Vec<_>, _>>()?;
    let key = PrivateKeyDer::from_pem_file(key)?;
    ServerConfig::builder_with_provider(provider(which))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(certs, key)?;
    Ok(json!({ "ok": true }))
}

fn offers(which: &str) -> Value {
    let p = provider(which);
    json!({
        "ciphers": p.cipher_suites.iter().map(|c| format!("{:?}", c.suite())).collect::<Vec<_>>(),
        "groups": p.kx_groups.iter().map(|g| format!("{:?}", g.name())).collect::<Vec<_>>(),
        "signatures": p.signature_verification_algorithms.supported_schemes().iter().map(|s| format!("{s:?}")).collect::<Vec<_>>(),
    })
}

fn roots() -> Value {
    webpki_roots::TLS_SERVER_ROOTS
        .iter()
        .map(|r| json!({ "key": hex(&r.subject_public_key_info) }))
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let said = match args[..] {
        ["connect", which, address, name, ca] => connect(which, address, name, ca, false),
        ["connect", which, address, name, ca, "own"] => connect(which, address, name, ca, true),
        ["server", which, cert, key] => server(which, cert, key),
        ["offers", which] => Ok(offers(which)),
        ["roots"] => Ok(roots()),
        ["decode", coding, file, max] => decode::decode(coding, file, max),
        _ => Err("not a command".into()),
    };
    println!("{}", said.unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() })));
}
