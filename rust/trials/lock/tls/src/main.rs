//! A trial of TLS with rustls, and of decoders in plain Rust. Each command prints one line of JSON.
//!   tls connect ring|aws PORT NAME CA-FILE|- [own]   connects to 127.0.0.1:PORT, checks the certificate for NAME
//!   tls server ring|aws CERT-FILE KEY-FILE           whether a listener could use the two files
//!   tls offers ring|aws                              what the client offers
//!   tls roots                                        subject and key of each built-in CA
//!   tls decode br|zstd|gzip|deflate FILE MAX         decodes at most MAX bytes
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
        "ring" => rustls::crypto::ring::default_provider(),
        _ => rustls::crypto::aws_lc_rs::default_provider(),
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn connect(which: &str, port: &str, name: &str, ca: &str, own: bool) -> Result<Value, Failure> {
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
    let tcp = std::net::TcpStream::connect(("127.0.0.1", port.parse::<u16>()?))?;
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

fn decode(coding: &str, file: &str, max: &str) -> Result<Value, Failure> {
    let from = std::io::BufReader::new(std::fs::File::open(file)?);
    let max: usize = max.parse()?;
    let mut decoder: Box<dyn Read> = match coding {
        "br" => Box::new(brotli_decompressor::Decompressor::new(from, 4096)),
        // 128 MiB, the most that Node takes too.
        "zstd" => Box::new(ruzstd::decoding::StreamingDecoder::new_with_max_window_size(from, 1 << 27)?),
        "gzip" => Box::new(flate2::read::MultiGzDecoder::new(from)),
        _ => Box::new(flate2::read::ZlibDecoder::new(from)),
    };
    let mut out = Vec::new();
    let mut piece = [0u8; 16384];
    let mut error = Value::Null;
    while out.len() < max {
        match decoder.read(&mut piece) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&piece[..n]),
            Err(e) => {
                error = json!(e.to_string());
                break;
            }
        }
    }
    out.truncate(max);
    let sum = out
        .iter()
        .fold(0u32, |sum, b| sum.wrapping_mul(31).wrapping_add(u32::from(*b)));
    Ok(json!({ "ok": error.is_null(), "bytes": out.len(), "sum": sum, "error": error }))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let said = match args[..] {
        ["connect", which, port, name, ca] => connect(which, port, name, ca, false),
        ["connect", which, port, name, ca, "own"] => connect(which, port, name, ca, true),
        ["server", which, cert, key] => server(which, cert, key),
        ["offers", which] => Ok(offers(which)),
        ["roots"] => Ok(roots()),
        ["decode", coding, file, max] => decode(coding, file, max),
        _ => Err("not a command".into()),
    };
    println!("{}", said.unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() })));
}
