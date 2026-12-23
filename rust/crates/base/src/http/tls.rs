//! The one place that makes a TLS connection, so that the package for it is named nowhere else.

pub mod name;

use crate::traits::Duplex;
use std::io;

/// The handshake over `stream`, with the certificate checked against `host`. Not written yet: the packages for TLS
/// wait for the owner's yes. Until then every TLS connection fails, and nothing is ever sent in the clear for one.
pub async fn connect(_stream: Box<dyn Duplex>, _host: &str) -> io::Result<Box<dyn Duplex>> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "TLS is not built in yet"))
}
