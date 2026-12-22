//! The interfaces between the parts (rust/INTERFACES.md). Not all written yet.

use std::future::Future;
use std::pin::Pin;
use tokio::io::{AsyncRead, AsyncWrite};

/// The future of a trait function, which `dyn` can hold.
pub type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A stream both ways: a socket, or a stream over a shared ssh connection.
pub trait Duplex: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Duplex for T {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pipe_is_a_duplex() {
        let (one, _other) = tokio::io::duplex(8);
        let _boxed: Box<dyn Duplex> = Box::new(one);
    }
}
