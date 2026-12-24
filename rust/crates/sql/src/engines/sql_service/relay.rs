//! src/kinds/engines/relay.js: the local relay of one run, for a client that cannot check a certificate. Not built yet:
//! it waits for the TLS connection of `ksp-base` that checks what `connector()` of the JavaScript checks.

use std::time::Duration;
use tokio::sync::watch;

pub const HOST: &str = "127.0.0.1";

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

/// An open relay: the port of 127.0.0.1, until it is dropped.
pub struct Relay(u16);

impl Relay {
    pub fn port(&self) -> u16 {
        self.0
    }
}

pub async fn open(_server: Server<'_>) -> Result<Relay, Failed> {
    Err(Failed::Refused {
        error: "the relay is not built yet".to_owned(),
        no_tls: false,
    })
}
