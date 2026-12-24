//! The one place that makes a TLS connection, so that the package for it is named nowhere else.
//!
//! It takes what Node takes or less: TLS 1.2 and 1.3, the built-in roots, the CAs of `extraCaFiles`, those of
//! `NODE_EXTRA_CA_CERTS`, and the system's when Node is told to use them. No setting turns a check off; only the relay
//! of a SQL client says what is checked (`connect_relay`).

pub mod name;
mod verify;

use crate::Env;
use crate::http::tcp;
use crate::traits::Duplex;
use crate::trust::{MAX_FILE_BYTES, extra_cas, read_limited_file};
use rustls::client::danger::ServerCertVerifier;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, InvalidMessage};
use std::io;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_rustls::TlsConnector;

/// The CAs of `extraCaFiles`, set once by `start`.
static EXTRA: OnceLock<Vec<CertificateDer<'static>>> = OnceLock::new();
/// The CAs that the environment of this process names, read at the first connection.
static BASE: OnceLock<Vec<CertificateDer<'static>>> = OnceLock::new();

/// Adds the certificates of these PEM texts to the roots of every later connection of the process
/// (`trustExtraCas`). Once only.
pub fn add_extra_cas(pems: &[&str]) -> Result<(), String> {
    let mut certificates = Vec::new();
    for pem in pems {
        let certificate = CertificateDer::from_pem_slice(pem.as_bytes());
        certificates.push(certificate.map_err(|_| "a certificate cannot be read".to_owned())?);
    }
    EXTRA
        .set(certificates)
        .map_err(|_| "extra CAs were already set".to_owned())
}

/// The CAs of `NODE_EXTRA_CA_CERTS`, and the system's under `--use-system-ca`. A file that cannot be read adds
/// nothing, as Node only warns of it.
fn from_environment(env: &Env) -> Vec<CertificateDer<'static>> {
    let mut certificates = Vec::new();
    let option = |wanted: &str| {
        env.get("NODE_OPTIONS")
            .is_some_and(|all| all.split(' ').any(|one| one == wanted))
    };
    if let Some(file) = env.get("NODE_EXTRA_CA_CERTS").filter(|file| !file.is_empty())
        && let Ok(bytes) = read_limited_file(file, false, MAX_FILE_BYTES)
    {
        // The reader of the bundle of psql and mysql, so that both take what Node takes.
        certificates.extend(
            extra_cas(&String::from_utf8_lossy(&bytes))
                .into_iter()
                .map(CertificateDer::from),
        );
    }
    if env.get("NODE_USE_SYSTEM_CA").is_some_and(|value| value == "1") || option("--use-system-ca") {
        certificates.extend(rustls_native_certs::load_native_certs().certs);
    }
    certificates
}

/// The handshake over `stream`, with the certificate checked against `host`.
pub async fn connect(stream: Box<dyn Duplex>, host: &str) -> io::Result<Box<dyn Duplex>> {
    connect_offering(stream, host, &[]).await
}

/// `connect` that offers HTTP/1.1 by ALPN, as the requests of Node do.
pub async fn connect_http(stream: Box<dyn Duplex>, host: &str) -> io::Result<Box<dyn Duplex>> {
    connect_offering(stream, host, &["http/1.1"]).await
}

async fn connect_offering(stream: Box<dyn Duplex>, host: &str, protocols: &[&str]) -> io::Result<Box<dyn Duplex>> {
    connect_with(stream, host, &of_this_process(), protocols).await
}

/// The CAs of the environment and of `extraCaFiles`.
fn of_this_process() -> Vec<CertificateDer<'static>> {
    let base = BASE.get_or_init(|| from_environment(&Env::from_process()));
    let mut cas = base.clone();
    cas.extend(EXTRA.get().into_iter().flatten().cloned());
    cas
}

/// What the relay of a client that cannot check a certificate asks of the server's (`connector` of
/// src/kinds/engines/relay.js).
#[derive(Clone, Copy, Debug)]
pub enum RelayRoots<'a> {
    /// Neither the chain nor the name; the signatures of the handshake are checked.
    Unchecked,
    /// The certificates of this PEM text alone, the `caFile` of the target.
    Only(&'a str),
    /// The built-in roots, the CAs of this process and those of the system.
    DefaultAndSystem,
}

/// The handshake of the relay over `stream`, checked against `name` as `roots` says. A peer that answers no TLS gives
/// the code `ERR_SSL_WRONG_VERSION_NUMBER`.
pub async fn connect_relay(stream: Box<dyn Duplex>, name: &str, roots: RelayRoots<'_>) -> io::Result<Box<dyn Duplex>> {
    let provider = provider();
    let verifier: Arc<dyn ServerCertVerifier> = match roots {
        RelayRoots::Unchecked => Arc::new(verify::Unchecked(provider.clone())),
        RelayRoots::Only(pem) => {
            let cas: Vec<_> = extra_cas(pem).into_iter().map(CertificateDer::from).collect();
            Arc::new(verify::Verifier::only(name, &cas, provider.clone(), UnixTime::now()).map_err(tls_error)?)
        }
        RelayRoots::DefaultAndSystem => {
            let mut cas = of_this_process();
            cas.extend(rustls_native_certs::load_native_certs().certs);
            Arc::new(verify::Verifier::new(name, &cas, provider.clone(), UnixTime::now()).map_err(tls_error)?)
        }
    };
    let server = match (ServerName::try_from(name.to_owned()), roots) {
        (Ok(server), _) => server,
        // Nothing is checked against it; an address is not sent to the server.
        (Err(_), RelayRoots::Unchecked) => ServerName::IpAddress(std::net::Ipv4Addr::UNSPECIFIED.into()),
        (Err(_), _) => return Err(other_name()),
    };
    handshake(stream, server, provider, verifier, &[]).await
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

fn tls_error(error: rustls::Error) -> io::Error {
    io::Error::other(error.to_string())
}

fn other_name() -> io::Error {
    failed("ERR_TLS_CERT_ALTNAME_INVALID", "not a name of a server".into())
}

fn failed(code: &str, message: String) -> io::Error {
    match verify::CODES.iter().find(|known| **known == code) {
        Some(code) => tcp::coded(io::ErrorKind::InvalidData, code, message),
        None => io::Error::new(io::ErrorKind::InvalidData, message),
    }
}

/// The handshake with the built-in roots and the CAs `cas`.
async fn connect_with(
    stream: Box<dyn Duplex>,
    host: &str,
    cas: &[CertificateDer<'static>],
    protocols: &[&str],
) -> io::Result<Box<dyn Duplex>> {
    let server = ServerName::try_from(host.to_owned()).map_err(|_| other_name())?;
    let provider = provider();
    let verifier = verify::Verifier::new(host, cas, provider.clone(), UnixTime::now()).map_err(tls_error)?;
    handshake(stream, server, provider, Arc::new(verifier), protocols).await
}

async fn handshake(
    stream: Box<dyn Duplex>,
    server: ServerName<'static>,
    provider: Arc<CryptoProvider>,
    verifier: Arc<dyn ServerCertVerifier>,
    protocols: &[&str],
) -> io::Result<Box<dyn Duplex>> {
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(tls_error)?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    config.alpn_protocols = protocols.iter().map(|one| one.as_bytes().to_vec()).collect();
    let connected = TlsConnector::from(Arc::new(config)).connect(server, stream).await;
    match connected {
        Ok(stream) => Ok(Box::new(EndsAtClose(stream))),
        Err(error) => {
            let inner = error.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>());
            match inner {
                Some(rustls::Error::General(code)) => Err(failed(code, format!("the certificate is refused: {code}"))),
                // The header of the first record is none of TLS.
                Some(rustls::Error::InvalidMessage(
                    InvalidMessage::InvalidContentType
                    | InvalidMessage::UnknownProtocolVersion
                    | InvalidMessage::MessageTooLarge,
                )) => Err(tcp::coded(
                    io::ErrorKind::InvalidData,
                    "ERR_SSL_WRONG_VERSION_NUMBER",
                    "wrong version number",
                )),
                _ => Err(error),
            }
        }
    }
}

/// A server that closes without the TLS goodbye has ended its reply, as Node reads it.
struct EndsAtClose<S>(S);

impl<S: AsyncRead + Unpin> AsyncRead for EndsAtClose<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match Pin::new(&mut self.0).poll_read(context, buffer) {
            Poll::Ready(Err(error)) if error.kind() == io::ErrorKind::UnexpectedEof => Poll::Ready(Ok(())),
            other => other,
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for EndsAtClose<S> {
    fn poll_write(mut self: Pin<&mut Self>, context: &mut Context<'_>, data: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(context, data)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(context)
    }
}

/// For the tests of this crate: the root of tests/data/tls-cases.json becomes an extra CA of the test process.
#[cfg(test)]
pub(crate) fn trust_the_test_root() {
    let all = crate::js::parse(include_str!("../../tests/data/tls-cases.json")).unwrap();
    // Set once: a second call changes nothing.
    add_extra_cas(&[all["certificates"]["root"]["pem"].as_str().unwrap()]).ok();
}

#[cfg(test)]
mod tests;
