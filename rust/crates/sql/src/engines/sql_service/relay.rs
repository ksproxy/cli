//! src/kinds/engines/relay.js: the local relay of one run, for a client that cannot check a certificate: ksproxy opens
//! the TLS connections to the server itself, and the client talks in plain text to a loopback port that lives as long as
//! the run. The listener is `openListener` of src/kinds/engines/tunnel.js, for one hold.

use ksp_base::http::tcp::{code_of, connect_tcp};
use ksp_base::http::tls::{RelayRoots, connect_relay};
use ksp_base::js;
use ksp_base::traits::{Boxed, Duplex};
use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{AbortHandle, JoinSet};

pub const HOST: &str = "127.0.0.1";
/// The most connections of the client at once.
const MOST_CONNECTIONS: usize = 16;

/// What the kind's `second_handshake` says of the first bytes that the server sends in a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// Wait for more.
    Wait,
    /// Pass them on to the client.
    Pass,
    /// A second handshake on the same connection.
    Again,
    Refuse,
}

/// The server a relay connects to: the address of the server or of the listener of a tunnel, and the name the
/// certificate is checked against.
pub struct Server<'a> {
    pub address: &'a str,
    pub port: u16,
    pub name: &'a str,
    pub checked: bool,
    pub ca_file: Option<&'a str>,
    pub second_handshake: Option<fn(&[u8]) -> Choice>,
    pub time: Duration,
    pub stop: watch::Receiver<bool>,
}

/// Why no relay was opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failed {
    /// The time limit, or a stop.
    TimedOut,
    /// `no_tls`: the server offers no TLS.
    Refused { error: String, no_tls: bool },
}

/// The TLS handshake over a TCP connection, checked the way of the run.
type Connector = Arc<dyn Fn(Box<dyn Duplex>) -> Boxed<'static, io::Result<Box<dyn Duplex>>> + Send + Sync>;

/// An open relay: a port of 127.0.0.1, until it is dropped, which ends every connection of the client too. It takes the
/// connections of any process of this machine, as the listener of a tunnel does.
pub struct Relay {
    port: u16,
    accepting: AbortHandle,
}

impl Relay {
    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}

/// What the message of a failed handshake says, as Node says it where only the code is known here.
fn words(error: &io::Error, name: &str) -> String {
    let said = match code_of(error) {
        Some("DEPTH_ZERO_SELF_SIGNED_CERT") => "self-signed certificate",
        Some("SELF_SIGNED_CERT_IN_CHAIN") => "self-signed certificate in certificate chain",
        Some("UNABLE_TO_VERIFY_LEAF_SIGNATURE") => "unable to verify the first certificate",
        Some("UNABLE_TO_GET_ISSUER_CERT") => "unable to get issuer certificate",
        Some("UNABLE_TO_GET_ISSUER_CERT_LOCALLY") => "unable to get local issuer certificate",
        Some("CERT_HAS_EXPIRED") => "certificate has expired",
        Some("CERT_NOT_YET_VALID") => "certificate is not yet valid",
        Some("CERT_SIGNATURE_FAILURE") => "certificate signature failure",
        Some("INVALID_PURPOSE") => "unsuitable certificate purpose",
        Some("PATH_LENGTH_EXCEEDED") => "path length constraint exceeded",
        Some("ERR_TLS_CERT_ALTNAME_INVALID") => {
            let kind = if name.parse::<IpAddr>().is_ok() { "IP" } else { "Host" };
            return format!("Hostname/IP does not match certificate's altnames: {kind}: {name}");
        }
        Some("ECONNRESET") => "read ECONNRESET",
        _ if error.kind() == io::ErrorKind::UnexpectedEof => {
            "Client network socket disconnected before secure TLS connection was established"
        }
        _ => return error.to_string(),
    };
    said.to_owned()
}

/// What Node says of a connection that could not be made to these addresses of `name`: the code and the address; of
/// a name with several addresses the code alone, as its error has no message.
fn not_reached(code: Option<&str>, name: &str, addresses: &[IpAddr], port: u16) -> Option<String> {
    let code = code?;
    if matches!(code, "ENOTFOUND" | "EAI_AGAIN") {
        return Some(format!("getaddrinfo {code} {name}"));
    }
    let mut each = addresses.iter().collect::<Vec<_>>();
    each.dedup();
    Some(match each[..] {
        [one] => format!("connect {code} {one}:{port}"),
        [] => format!("connect {code} {name}:{port}"),
        _ => code.to_owned(),
    })
}

/// A connection to the address, or the words of Node for why there is none.
async fn reach(address: &str, port: u16) -> Result<TcpStream, Failed> {
    match connect_tcp(address, port).await {
        Ok(connected) => Ok(connected),
        Err(error) => {
            let found = tokio::net::lookup_host((address, port)).await;
            let found: Vec<IpAddr> = found.map(|all| all.map(|one| one.ip()).collect()).unwrap_or_default();
            let said = not_reached(code_of(&error), address, &found, port);
            let error = said.unwrap_or_else(|| error.to_string());
            Err(Failed::Refused { error, no_tls: false })
        }
    }
}

/// The handshake of one connection, `name` for the message of a failure.
async fn handshake(connect: &Connector, raw: Box<dyn Duplex>, name: &str) -> Result<Box<dyn Duplex>, Failed> {
    connect(raw).await.map_err(|error| Failed::Refused {
        no_tls: matches!(
            code_of(&error),
            Some("ERR_SSL_WRONG_VERSION_NUMBER" | "ERR_SSL_PACKET_LENGTH_TOO_LONG")
        ),
        error: words(&error, name),
    })
}

/// The check of the certificate of the run: with `checked`, it is signed by the CA of `ca_file`, else by a CA that the
/// process or the system trusts, and names `name`; without it nothing is checked. The CA file is read once.
fn connector(server: &Server<'_>) -> Result<Connector, Failed> {
    let pem = match server.ca_file.filter(|_| server.checked) {
        None => None,
        Some(file) => match std::fs::read(file) {
            Ok(pem) => Some(Arc::<str>::from(String::from_utf8_lossy(&pem).into_owned())),
            Err(error) => {
                let error = js::system_error(&error, "open", &[file]);
                return Err(Failed::Refused { error, no_tls: false });
            }
        },
    };
    let (checked, name) = (server.checked, Arc::<str>::from(server.name));
    Ok(Arc::new(move |stream| {
        let (pem, name) = (pem.clone(), name.clone());
        Box::pin(async move {
            let roots = match &pem {
                _ if !checked => RelayRoots::Unchecked,
                Some(pem) => RelayRoots::Only(pem),
                None => RelayRoots::DefaultAndSystem,
            };
            connect_relay(stream, &name, roots).await
        })
    }))
}

/// Opens the relay: one connection first, so that a server that cannot be reached or does not verify fails before any
/// client starts, then a listener on 127.0.0.1, each connection to which gets a TLS connection of its own, checked the
/// same way. Nothing of the client is sent before that check passed. The first connection counts in the time limit.
pub async fn open(server: Server<'_>) -> Result<Relay, Failed> {
    let connect = connector(&server)?;
    open_with(server, connect).await
}

async fn open_with(server: Server<'_>, connect: Connector) -> Result<Relay, Failed> {
    let mut stop = server.stop.clone();
    let first = async {
        let raw = reach(server.address, server.port).await?;
        handshake(&connect, Box::new(raw), server.name).await.map(drop)
    };
    let stopped = async {
        // A stop sender that is gone stops nothing.
        if stop.wait_for(|stop| *stop).await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        biased;
        () = stopped => return Err(Failed::TimedOut),
        () = tokio::time::sleep(server.time) => return Err(Failed::TimedOut),
        done = first => done?,
    }
    let listener = TcpListener::bind((HOST, 0)).await;
    let bound = listener.and_then(|listener| Ok((listener.local_addr()?.port(), listener)));
    let (port, listener) = bound.map_err(|error| Failed::Refused {
        error: js::system_error(&error, "listen", &[HOST]),
        no_tls: false,
    })?;
    let to = Arc::new(To {
        address: server.address.to_owned(),
        port: server.port,
        name: server.name.to_owned(),
        second_handshake: server.second_handshake,
        connect,
    });
    let accepting = tokio::spawn(accept(listener, to)).abort_handle();
    Ok(Relay { port, accepting })
}

struct To {
    address: String,
    port: u16,
    name: String,
    second_handshake: Option<fn(&[u8]) -> Choice>,
    connect: Connector,
}

/// The connections end with this task.
async fn accept(listener: TcpListener, to: Arc<To>) {
    let mut open = JoinSet::new();
    loop {
        let Ok((client, _)) = listener.accept().await else {
            // Such as no free file descriptor: the next try must not turn in circles.
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        };
        while open.try_join_next().is_some() {}
        if open.len() < MOST_CONNECTIONS {
            open.spawn(join(client, to.clone()));
        }
    }
}

/// One connection of the client, joined to a TLS connection of its own. Both are closed when it ends.
async fn join(mut client: TcpStream, to: Arc<To>) {
    let Ok(raw) = reach(&to.address, to.port).await else {
        return;
    };
    match to.second_handshake {
        None => {
            if let Ok(mut server) = handshake(&to.connect, Box::new(raw), &to.name).await {
                // How it ended says nothing more: both are closed then.
                let _ = copy_bidirectional(&mut client, &mut server).await;
            }
        }
        Some(choose) => renegotiating(client, Shared(Arc::new(Mutex::new(raw))), &to, choose).await,
    }
}

/// The TCP connection that two TLS sessions follow each other on: a session that is left behind is dropped, which sends
/// nothing and leaves the connection open.
#[derive(Clone)]
struct Shared(Arc<Mutex<TcpStream>>);

impl Shared {
    fn with<T>(&self, run: impl FnOnce(Pin<&mut TcpStream>) -> T) -> T {
        let mut stream = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        run(Pin::new(&mut stream))
    }
}

impl AsyncRead for Shared {
    fn poll_read(self: Pin<&mut Self>, context: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        self.with(|stream| stream.poll_read(context, buffer))
    }
}

impl AsyncWrite for Shared {
    fn poll_write(self: Pin<&mut Self>, context: &mut Context<'_>, data: &[u8]) -> Poll<io::Result<usize>> {
        self.with(|stream| stream.poll_write(context, data))
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.with(|stream| stream.poll_flush(context))
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.with(|stream| stream.poll_shutdown(context))
    }
}

/// The connection of a server that may ask for a second handshake. `choose`, the kind's, judges the first bytes that the
/// server sends in a session. A second handshake starts only when it says so of the first bytes of the first session,
/// after the client wrote something: once per connection, at no later point, and never by anything the client sends. It
/// has the checks of the first. The bytes that asked for it reach the client only once it passed; when it does not pass,
/// the connection ends. After the first bytes of a session were passed on, nothing is looked at.
async fn renegotiating(client: TcpStream, raw: Shared, to: &To, choose: fn(&[u8]) -> Choice) {
    let Ok(session) = handshake(&to.connect, Box::new(raw.clone()), &to.name).await else {
        return;
    };
    let (mut from_client, mut to_client) = client.into_split();
    let (mut from_server, mut to_server) = tokio::io::split(session);
    let (mut held, mut spoken, mut again, mut writing) = (Vec::new(), false, false, true);
    let (mut of_client, mut of_server) = (vec![0; 16 * 1024], vec![0; 16 * 1024]);
    loop {
        tokio::select! {
            // What the server sent is taken before more is written to it, so that it never waits for a reader.
            biased;
            read = from_server.read(&mut of_server) => {
                let Ok(n @ 1..) = read else { return };
                held.extend_from_slice(&of_server[..n]);
                match choose(&held) {
                    Choice::Wait => {}
                    Choice::Pass => break,
                    Choice::Again if spoken && !again => {
                        again = true;
                        let asked = std::mem::take(&mut held);
                        drop((from_server, to_server));
                        let Ok(session) = handshake(&to.connect, Box::new(raw.clone()), &to.name).await else {
                            return;
                        };
                        (from_server, to_server) = tokio::io::split(session);
                        if to_client.write_all(&asked).await.is_err() {
                            return;
                        }
                    }
                    Choice::Again | Choice::Refuse => return,
                }
            }
            read = from_client.read(&mut of_client), if writing => match read {
                Ok(0) => {
                    writing = false;
                    if to_server.shutdown().await.is_err() {
                        return;
                    }
                }
                Ok(n) => {
                    spoken = true;
                    let sent = to_server.write_all(&of_client[..n]).await;
                    if sent.is_err() || to_server.flush().await.is_err() {
                        return;
                    }
                }
                Err(_) => return,
            },
        }
    }
    if to_client.write_all(&held).await.is_err() {
        return;
    }
    // Nothing is looked at any more: both ways are copied at once. How it ended says nothing more.
    if writing {
        let mut session = from_server.unsplit(to_server);
        let Ok(mut client) = from_client.reunite(to_client) else {
            return;
        };
        let _ = copy_bidirectional(&mut client, &mut session).await;
    } else {
        let _ = tokio::io::copy(&mut from_server, &mut to_client).await;
    }
}

#[cfg(test)]
mod tests;
