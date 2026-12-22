//! The one way to open a TCP connection, for every part of ksproxy: the addresses of a name are tried as Node tries
//! them (autoSelectFamily), so that a dead first address does not hold the call until the system gives up. Open no TCP
//! connection with `TcpStream::connect` of a name elsewhere.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::TcpStream;

/// What Node waits for one address before it tries the next.
const ATTEMPT: Duration = Duration::from_millis(250);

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
                .unwrap_or_else(|_| Err(io::Error::from(io::ErrorKind::TimedOut)))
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
    Err(first.unwrap_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the name has no address")))
}

async fn connect_resolved(resolve: impl Future<Output = io::Result<Vec<SocketAddr>>>) -> io::Result<TcpStream> {
    in_turn(in_order(resolve.await?), ATTEMPT, TcpStream::connect).await
}

/// A connection to `host`, a name or an address, at `port`. The caller sets the limit of the whole.
pub async fn connect_tcp(host: &str, port: u16) -> io::Result<TcpStream> {
    connect_resolved(async { Ok(tokio::net::lookup_host((host, port)).await?.collect()) }).await
}

#[cfg(test)]
mod tests;
