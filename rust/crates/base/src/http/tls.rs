//! The one place that makes a TLS connection, so that the package for it is named nowhere else.

use std::io;
use tokio::io::{AsyncRead, AsyncWrite};

/// A connected byte stream: a socket, the stream of an ssh tunnel, or TLS over one of them.
pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// The handshake over `stream`, with the certificate checked against `host`. Not written yet: the packages for TLS
/// wait for the owner's yes. Until then every TLS connection fails, and nothing is ever sent in the clear for one.
pub async fn connect(_stream: Box<dyn Stream>, _host: &str) -> io::Result<Box<dyn Stream>> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "TLS is not built in yet"))
}
