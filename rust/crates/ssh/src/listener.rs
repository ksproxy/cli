//! The loopback port of a tunnel (`openListener` and `join` of src/kinds/engines/tunnel.js), for a kind whose client is
//! a program.

use crate::askpass::listen_error;
use ksp_base::traits::RouteStream;
use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

pub const MAX_LISTENER_CONNECTIONS: usize = 16;
pub const HOST: &str = "127.0.0.1";

/// Gives one stream to the service, over ssh or through a cluster, or why there is none. It is called while the gate of the listener is held: it must
/// not use the listener.
pub type Connect = dyn Fn() -> Result<Box<dyn RouteStream>, String> + Send + Sync;

/// Joins an accepted socket and a stream, both ways, each end passed on (half close). When the socket closes or `end`
/// turns true, the stream is dropped, which ends what is behind it; when the stream closes, the socket is closed. Done once both are gone.
async fn join(mut socket: TcpStream, mut stream: Box<dyn RouteStream>, mut end: watch::Receiver<bool>) {
    let handle = stream.handle();
    tokio::select! {
        // How it ended says nothing more: both are closed then.
        _ = copy_bidirectional(&mut socket, &mut stream) => {}
        () = handle.broken() => {}
        _ = end.wait_for(|end| *end) => {}
    }
    drop((stream, socket));
    handle.closed().await;
}

struct Pair {
    /// The holds that were taken when it was accepted.
    owners: HashSet<u64>,
    end: watch::Sender<bool>,
}

#[derive(Default)]
struct Gate {
    closing: bool,
    /// The number of the last hold or connection.
    last: u64,
    holds: HashSet<u64>,
    /// The connections that count toward the limit: one that is ending does not.
    live: HashMap<u64, Pair>,
}

impl Gate {
    fn number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// Ends every connection that no hold but `gone` keeps; all of them without `gone`.
    fn drop_pairs(&mut self, gone: Option<u64>) {
        self.live.retain(|_, pair| {
            if let Some(gone) = gone {
                pair.owners.remove(&gone);
                if !pair.owners.is_empty() {
                    return true;
                }
            }
            pair.end.send_replace(true);
            false
        });
    }
}

struct Inner {
    gate: Mutex<Gate>,
    holds: watch::Sender<usize>,
    /// How many connections are not gone yet, the ending ones included.
    open: watch::Sender<usize>,
    /// The port is to be closed.
    stop: watch::Sender<bool>,
    port_closed: watch::Sender<bool>,
}

impl Inner {
    fn gate(&self) -> MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn accepted(self: &Arc<Self>, socket: TcpStream, connect: &Connect) {
        let mut gate = self.gate();
        if gate.closing || gate.holds.is_empty() || gate.live.len() >= MAX_LISTENER_CONNECTIONS {
            return;
        }
        // It is code of the route: a panic there costs this client, as an error does, and not the port. Nothing of the
        // listener is half done meanwhile.
        let Ok(Ok(stream)) = catch_unwind(AssertUnwindSafe(connect)) else {
            return;
        };
        let (end, ends) = watch::channel(false);
        let owners = gate.holds.clone();
        let number = gate.number();
        gate.live.insert(number, Pair { owners, end });
        self.open.send_modify(|open| *open += 1);
        // A runtime that is ending drops the task at once, and the place takes this lock then.
        drop(gate);
        let place = Place {
            inner: self.clone(),
            number,
        };
        tokio::spawn(async move {
            join(socket, stream, ends).await;
            drop(place);
        });
    }

    async fn accept(self: Arc<Self>, port: Port, connect: Arc<Connect>) {
        let mut stop = self.stop.subscribe();
        loop {
            let accepted = tokio::select! {
                biased;
                _ = stop.wait_for(|stop| *stop) => break,
                accepted = port.listener.accept() => accepted,
            };
            match accepted {
                Ok((socket, _)) => self.accepted(socket, connect.as_ref()),
                // Such as no free file descriptor: the next try must not turn in circles.
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        }
    }
}

/// The place of one connection. It is given back when this is dropped: also after a panic in the stream, and with a
/// runtime that ends.
struct Place {
    inner: Arc<Inner>,
    number: u64,
}

impl Drop for Place {
    fn drop(&mut self) {
        self.inner.gate().live.remove(&self.number);
        self.inner.open.send_modify(|open| *open -= 1);
    }
}

/// The open port. The fields are dropped in this order: it is told as closed once it is.
struct Port {
    listener: TcpListener,
    _closed: Closed,
}

struct Closed(Arc<Inner>);

impl Drop for Closed {
    fn drop(&mut self) {
        self.0.port_closed.send_replace(true);
    }
}

/// A port of 127.0.0.1 that the system chooses. Each connection is joined to one stream. A connection is taken only while
/// the gate is held, no close was asked, and fewer than `MAX_LISTENER_CONNECTIONS` are open; any other is closed at
/// once. A connection belongs to the holds that were taken when it was accepted, and is closed when the last of those
/// is released: one that another process made during a call never outlives the calls that ran then.
pub struct Listener {
    port: u16,
    inner: Arc<Inner>,
}

/// The gate is open while it lives.
#[must_use = "the gate closes when it is dropped"]
pub struct Hold(Option<(Arc<Inner>, u64)>);

impl Drop for Hold {
    fn drop(&mut self) {
        let Some((inner, mine)) = self.0.take() else {
            return;
        };
        let mut gate = inner.gate();
        gate.holds.remove(&mine);
        gate.drop_pairs(Some(mine));
        inner.holds.send_replace(gate.holds.len());
    }
}

impl Listener {
    pub async fn open(connect: Arc<Connect>) -> Result<Listener, String> {
        let bound = TcpListener::bind((HOST, 0)).await;
        let bound = bound.and_then(|listener| Ok((listener.local_addr()?.port(), listener)));
        let (port, listener) = bound.map_err(|error| listen_error(error, HOST))?;
        let inner = Arc::new(Inner {
            gate: Mutex::default(),
            holds: watch::channel(0).0,
            open: watch::channel(0).0,
            stop: watch::channel(false).0,
            port_closed: watch::channel(false).0,
        });
        let listening = Port {
            listener,
            _closed: Closed(inner.clone()),
        };
        tokio::spawn(inner.clone().accept(listening, connect));
        Ok(Listener { port, inner })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Opens the gate; nothing once a close was asked.
    pub fn hold(&self) -> Hold {
        let mut gate = self.inner.gate();
        if gate.closing {
            return Hold(None);
        }
        let mine = gate.number();
        gate.holds.insert(mine);
        self.inner.holds.send_replace(gate.holds.len());
        Hold(Some((self.inner.clone(), mine)))
    }

    /// Takes no new hold from the call on, waits for the holds to end, then closes the port and every connection, and
    /// is done once they are all gone.
    pub fn close(&self) -> impl Future<Output = ()> + Send + use<> {
        let inner = self.inner.clone();
        inner.gate().closing = true;
        async move {
            // Each sender is here, so no wait ends before its time.
            inner.holds.subscribe().wait_for(|holds| *holds == 0).await.ok();
            inner.stop.send_replace(true);
            inner.gate().drop_pairs(None);
            inner.port_closed.subscribe().wait_for(|closed| *closed).await.ok();
            inner.open.subscribe().wait_for(|open| *open == 0).await.ok();
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let mut gate = self.inner.gate();
        gate.closing = true;
        self.inner.stop.send_replace(true);
        gate.drop_pairs(None);
    }
}
