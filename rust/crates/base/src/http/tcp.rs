//! The one way to open a TCP connection, for every part of ksproxy: the addresses of a name are tried as Node tries
//! them (autoSelectFamily), so that a dead first address does not hold the call until the system gives up. Open no TCP
//! connection with `TcpStream::connect` of a name elsewhere.

use std::fmt;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::TcpStream;

/// What Node waits for one address before it tries the next.
const ATTEMPT: Duration = Duration::from_millis(250);

/// A failure that has no number of the system, with the code that Node gives it.
#[derive(Debug)]
struct Coded(&'static str, String);

impl fmt::Display for Coded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.1)
    }
}

impl std::error::Error for Coded {}

pub(crate) fn coded(kind: io::ErrorKind, code: &'static str, message: impl Into<String>) -> io::Error {
    io::Error::new(kind, Coded(code, message.into()))
}

/// The code of a failed connection, as Node names it: for the fixed reason of the doctor checks.
pub fn code_of(error: &io::Error) -> Option<&'static str> {
    let coded = error.get_ref().and_then(|inner| inner.downcast_ref::<Coded>());
    coded.map(|c| c.0).or_else(|| crate::js::error_code(error))
}

/// The families take turns, beginning with that of the first address; each address once.
fn in_order(addresses: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let Some(first) = addresses.first().map(SocketAddr::is_ipv6) else {
        return addresses;
    };
    let mut families = [Vec::new(), Vec::new()];
    for address in addresses {
        let family = &mut families[usize::from(address.is_ipv6() != first)];
        if !family.contains(&address) {
            family.push(address);
        }
    }
    let [mut one, mut other] = families.map(Vec::into_iter);
    let mut out = Vec::new();
    loop {
        let (a, b) = (one.next(), other.next());
        if a.is_none() && b.is_none() {
            return out;
        }
        out.extend(a.into_iter().chain(b));
    }
}

/// One address after the other: each but the last is given up after `wait`. The error is the first one.
async fn in_turn<T, F: Future<Output = io::Result<T>>>(
    addresses: Vec<SocketAddr>,
    wait: Duration,
    connect: impl Fn(SocketAddr) -> F,
) -> io::Result<T> {
    let last = addresses.len().saturating_sub(1);
    let mut first = None;
    for (at, address) in addresses.into_iter().enumerate() {
        let tried = if at < last {
            tokio::time::timeout(wait, connect(address))
                .await
                .unwrap_or_else(|_| Err(coded(io::ErrorKind::TimedOut, "ETIMEDOUT", "the connection timed out")))
        } else {
            connect(address).await
        };
        match tried {
            Ok(connected) => return Ok(connected),
            Err(error) => {
                first.get_or_insert(error);
            }
        }
    }
    Err(first.unwrap_or_else(|| coded(io::ErrorKind::NotFound, "ENOTFOUND", "the name has no address")))
}

async fn connect_resolved(resolve: impl Future<Output = io::Result<Vec<SocketAddr>>>) -> io::Result<TcpStream> {
    in_turn(in_order(resolve.await?), ATTEMPT, TcpStream::connect).await
}

/// The library gives no number for a failed lookup, only its words.
fn lookup_code(words: &str) -> &'static str {
    if words.contains("Temporary failure") || words.contains("Try again") {
        "EAI_AGAIN"
    } else {
        "ENOTFOUND"
    }
}

/// A connection to `host`, a name or an address, at `port`. The caller sets the limit of the whole.
pub async fn connect_tcp(host: &str, port: u16) -> io::Result<TcpStream> {
    let resolve = async {
        let found = tokio::net::lookup_host((host, port)).await.map_err(|error| {
            let code = lookup_code(&error.to_string());
            coded(error.kind(), code, error.to_string())
        })?;
        Ok(found.collect())
    };
    connect_resolved(resolve).await
}

#[cfg(test)]
mod tests;
