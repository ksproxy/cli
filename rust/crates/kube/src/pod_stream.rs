//! One stream to a port of a pod, through the kubectl proxy of the forwards on its socket file
//! (src/kinds/engines/pod-stream.js). What the owner may see of a failure is one of the fixed texts of `reasons`, never
//! the text of the cluster, which can hold addresses, paths and the names of logins.

use crate::forward::Place;
use http_body_util::{BodyExt, Empty};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use ksp_base::js;
use ksp_base::traits::{Boxed, Duplex, RouteStream, Stop, StreamEnd, stopped};
use serde_json::{Map, Value};
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, ready};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};
use tokio::net::UnixStream;
use tokio::sync::watch;
use tokio::time::Instant;

/// The fixed reasons of a failure (`REASONS`).
pub mod reasons {
    pub const PROXY_GONE: &str = "the kubectl proxy of the forwards does not answer";
    pub const SLOW: &str = "the cluster did not answer in time";
    pub const LOGIN: &str = "the login of the cluster was refused or failed";
    pub const FORBIDDEN: &str = "the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md";
    pub const NOT_FOUND: &str = "the service or the pod was not found";
    pub const EXTERNAL_NAME: &str = "the service is of the type ExternalName, which has no pod";
    pub const NO_SELECTOR: &str = "the service has no selector, so no pod";
    pub const NO_PORT: &str = "the service has no such port";
    pub const NO_POD: &str = "the service has no ready pod";
    pub const POD_NOT_RUNNING: &str = "the pod is not running";
    pub const NO_NAMED_PORT: &str = "the pod has no port of the name the service gives";
    pub const REFUSED: &str = "the pod refused the connection on that port";
    pub const UNREACHABLE: &str = "the port of the pod could not be reached";
    pub const UPGRADE: &str = "the cluster refused the stream";
    pub const PROTOCOL: &str = "the cluster broke the stream protocol";
    pub const ANSWER: &str = "the cluster gave an answer that could not be read";

    pub const ALL: [&str; 16] = [
        PROXY_GONE,
        SLOW,
        LOGIN,
        FORBIDDEN,
        NOT_FOUND,
        EXTERNAL_NAME,
        NO_SELECTOR,
        NO_PORT,
        NO_POD,
        POD_NOT_RUNNING,
        NO_NAMED_PORT,
        REFUSED,
        UNREACHABLE,
        UPGRADE,
        PROTOCOL,
        ANSWER,
    ];
}

/// The largest message the server may send, also in pieces.
pub const MAX_MESSAGE: usize = 16 * 1024 * 1024;
/// The time for the address of the pod and the upgrade.
pub const STREAM_OPEN: Duration = Duration::from_millis(10_000);

/// The fixed reason of an HTTP status from the proxy or the API server, or None for 2xx.
pub(crate) fn status_reason(status: u16) -> Option<&'static str> {
    match status {
        200..=299 => None,
        401 => Some(reasons::LOGIN),
        403 => Some(reasons::FORBIDDEN),
        404 => Some(reasons::NOT_FOUND),
        // kubectl proxy answers 500 when it could not get the credentials of its login.
        500 => Some(reasons::LOGIN),
        _ => Some(reasons::ANSWER),
    }
}

/// The status and the body of a GET through the socket file.
async fn get(socket: &str, path: &str) -> Result<(u16, Vec<u8>), &'static str> {
    let gone = |_| reasons::PROXY_GONE;
    let stream = UnixStream::connect(socket).await.map_err(gone)?;
    let (mut send, connection) = hyper::client::conn::http1::handshake::<_, Empty<Bytes>>(TokioIo::new(stream))
        .await
        .map_err(|_| reasons::PROXY_GONE)?;
    let request = hyper::Request::get(path)
        .header("host", "localhost")
        .header("accept", "application/json")
        .body(Empty::new())
        .map_err(|_| reasons::PROXY_GONE)?;
    let answer = async {
        let response = send.send_request(request).await.map_err(|_| reasons::PROXY_GONE)?;
        let status = response.status().as_u16();
        let mut body = response.into_body();
        let mut read = Vec::new();
        while let Some(frame) = body.frame().await {
            // A body cut off before its end is the proxy that went away.
            if let Ok(data) = frame.map_err(|_| reasons::PROXY_GONE)?.into_data() {
                if read.len() + data.len() > MAX_MESSAGE {
                    return Err(reasons::ANSWER);
                }
                read.extend_from_slice(&data);
            }
        }
        Ok((status, read))
    };
    // The connection is driven beside the answer, and dropped with it.
    tokio::pin!(connection, answer);
    tokio::select! {
        biased;
        answered = &mut answer => answered,
        _ = &mut connection => answer.await,
    }
}

/// GET of a path of the API through the socket file, all of it within `limit` and until `stop`: the body read as JSON.
pub async fn api_get(socket: &str, path: &str, limit: Duration, stop: Option<Stop>) -> Result<Value, &'static str> {
    let stop = async {
        match stop {
            Some(stop) => stopped(stop).await,
            None => std::future::pending().await,
        }
    };
    let (status, body) = tokio::select! {
        biased;
        () = stop => return Err(reasons::PROXY_GONE),
        () = tokio::time::sleep(limit) => return Err(reasons::SLOW),
        answer = get(socket, path) => answer?,
    };
    if let Some(reason) = status_reason(status) {
        return Err(reason);
    }
    js::parse(&String::from_utf8_lossy(&body)).map_err(|_| reasons::ANSWER)
}

/// The protocol of the stream. Each message starts with its channel: 0 the data, 1 the errors; the server first sends the
/// port, 2 bytes, on each of them.
pub const PROTOCOL: &str = "v4.channel.k8s.io";
const DATA: u8 = 0;
const ERRORS: u8 = 1;
/// The largest piece of data in one message we send.
pub const MAX_SEND: usize = 64 * 1024;
const ERROR_CAP: usize = 4096;
/// A ping is answered only while at most this many bytes wait to be sent, and only the latest one: a server that sends
/// pings and never reads cannot make the pongs grow.
pub const PONG_CAP: usize = 64 * 1024;
/// The time for the close of the socket after the close message.
const CLOSE_GRACE: Duration = Duration::from_millis(1000);

/// What an owner of the object sees, `isObject` of the JavaScript.
fn object(value: Option<&Value>) -> Option<&Map<String, Value>> {
    value.and_then(Value::as_object)
}

fn list(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// Whether a pod can take a connection: running, ready, and not being deleted.
fn ready(pod: &Value) -> bool {
    let Some(pod) = pod.as_object() else {
        return false;
    };
    let Some(status) = object(pod.get("status")) else {
        return false;
    };
    if status.get("phase").and_then(Value::as_str) != Some("Running")
        || object(pod.get("metadata"))
            .and_then(|metadata| metadata.get("deletionTimestamp"))
            .is_some_and(js::is_truthy)
    {
        return false;
    }
    list(status.get("conditions")).iter().any(|c| {
        c.get("type").and_then(Value::as_str) == Some("Ready")
            && c.get("status").and_then(Value::as_str) == Some("True")
    })
}

/// A whole number, `Number.isInteger`.
fn integer(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| n.fract() == 0.0)
}

/// The port of a container of the pod that has this name.
fn named_port(pod: &Value, name: &str) -> Option<f64> {
    list(pod.get("spec").and_then(|spec| spec.get("containers")))
        .iter()
        .flat_map(|container| list(container.get("ports")))
        .filter(|port| port.get("name").and_then(Value::as_str) == Some(name))
        .find_map(|port| port.get("containerPort").and_then(integer))
}

fn pod_name(pod: &Value) -> Option<&str> {
    pod.get("metadata")?.get("name")?.as_str()
}

/// The pod and its port for a place of an entry, asked anew for each connection: a named pod must be running, and the
/// port is its own; for a service, its port of that number gives the target port (a number, or a name looked up in the
/// pod), and the first ready pod of its selector, by name, is taken.
pub async fn find_pod(
    socket: &str,
    place: &Place,
    limit: Duration,
    stop: Option<Stop>,
) -> Result<(String, i64), &'static str> {
    let ns = format!("/api/v1/namespaces/{}", js::encode_uri_component(&place.namespace));
    if let Some(pod) = &place.pod {
        let path = format!("{ns}/pods/{}", js::encode_uri_component(pod));
        let found = api_get(socket, &path, limit, stop).await?;
        if found
            .get("status")
            .and_then(|status| status.get("phase"))
            .and_then(Value::as_str)
            != Some("Running")
        {
            return Err(reasons::POD_NOT_RUNNING);
        }
        return Ok((pod.clone(), place.port));
    }
    let path = format!("{ns}/services/{}", js::encode_uri_component(&place.service));
    let service = api_get(socket, &path, limit, stop.clone()).await?;
    let spec = object(service.get("spec"));
    let field = |key: &str| spec.and_then(|spec| spec.get(key));
    if field("type").and_then(Value::as_str) == Some("ExternalName") {
        return Err(reasons::EXTERNAL_NAME);
    }
    let Some(selector) = object(field("selector")).filter(|selector| !selector.is_empty()) else {
        return Err(reasons::NO_SELECTOR);
    };
    let port = list(field("ports"))
        .iter()
        .find(|p| p.get("port").and_then(Value::as_f64) == Some(place.port as f64))
        .ok_or(reasons::NO_PORT)?;
    let selector: Vec<String> = selector
        .iter()
        // A value that has no text (an object with its own toString) throws in Node, and is then taken for the proxy.
        .map(|(key, value)| Some(format!("{key}={}", js::try_to_text(value)?)))
        .collect::<Option<_>>()
        .ok_or(reasons::PROXY_GONE)?;
    let path = format!(
        "{ns}/pods?labelSelector={}",
        js::encode_uri_component(&selector.join(","))
    );
    let found = api_get(socket, &path, limit, stop).await?;
    let mut pods: Vec<(&str, &Value)> = list(found.get("items"))
        .iter()
        .filter(|pod| ready(pod))
        .filter_map(|pod| Some((pod_name(pod)?, pod)))
        .collect();
    pods.sort_by(|a, b| js::compare_units(a.0, b.0));
    let (name, pod) = pods.first().ok_or(reasons::NO_POD)?;
    let number = match port.get("targetPort") {
        None | Some(Value::Null) => Some(place.port as f64),
        Some(Value::String(target)) => named_port(pod, target),
        Some(target) => integer(target),
    };
    match number {
        Some(number) if (1.0..=65535.0).contains(&number) => Ok(((*name).to_owned(), number as i64)),
        _ => Err(reasons::NO_NAMED_PORT),
    }
}

/// One frame of a client: FIN, the op code, the mask bit, the length in 1, 3 or 9 bytes, the mask, the masked payload.
pub fn client_frame(op: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let len = payload.len();
    let mut out = Vec::with_capacity(len + 14);
    out.push(0x80 | op);
    if len < 126 {
        out.push(0x80 | len as u8);
    } else if let Ok(short) = u16::try_from(len) {
        out.push(0x80 | 126);
        out.extend_from_slice(&short.to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(&mask);
    out.extend(payload.iter().zip(mask.iter().cycle()).map(|(byte, mask)| byte ^ mask));
    out
}

/// One whole message of the server: the pieces of a message are joined; control frames come as they are.
pub struct Message {
    pub op: u8,
    pub payload: Vec<u8>,
}

/// The reader of the frames of the server, in any pieces. It keeps the bytes of the frame that is not whole, and the
/// pieces of the message that is not whole, each in one buffer.
#[derive(Default)]
pub struct FrameReader {
    held: Vec<u8>,
    /// The bytes the next frame needs, as far as its head tells.
    need: usize,
    pieces: Option<Vec<u8>>,
    piece_op: u8,
}

impl FrameReader {
    /// The messages that the bytes complete. A masked frame, a reserved bit or op code, a message over `MAX_MESSAGE` (as
    /// soon as the head of its frame is read), a control frame in pieces or over 125 bytes, a continuation without a
    /// start and a new message before the last one ended break the protocol.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<Message>, &'static str> {
        const BROKEN: &str = reasons::PROTOCOL;
        self.held.extend_from_slice(chunk);
        let mut out = Vec::new();
        let mut from = 0;
        loop {
            let buffer = &self.held[from..];
            if buffer.len() < self.need.max(2) {
                break;
            }
            let fin = buffer[0] & 0x80 != 0;
            let op = buffer[0] & 0x0f;
            if buffer[0] & 0x70 != 0 || buffer[1] & 0x80 != 0 || (op > 2 && op < 8) || op > 10 {
                return Err(BROKEN);
            }
            let mut len = usize::from(buffer[1] & 0x7f);
            let mut at = 2;
            if len == 126 {
                at = 4;
                if let Some(bytes) = buffer.get(2..4) {
                    len = bytes.iter().fold(0, |n, b| n << 8 | usize::from(*b));
                }
            } else if len == 127 {
                at = 10;
                if let Some(bytes) = buffer.get(2..10) {
                    let big = bytes.iter().fold(0u64, |n, b| n << 8 | u64::from(*b));
                    if big > MAX_MESSAGE as u64 {
                        return Err(BROKEN);
                    }
                    len = big as usize;
                }
            }
            if op >= 8 && (!fin || at > 2) {
                return Err(BROKEN);
            }
            let kept = self.pieces.as_ref().map_or(0, Vec::len);
            if op == 0 && buffer.len() >= at && kept + len > MAX_MESSAGE {
                return Err(BROKEN);
            }
            self.need = if buffer.len() < at { at } else { at + len };
            if buffer.len() < self.need {
                break;
            }
            let payload = &buffer[at..self.need];
            from += self.need;
            self.need = 0;
            if op >= 8 {
                out.push(Message {
                    op,
                    payload: payload.to_vec(),
                });
            } else if op == 0 {
                let pieces = self.pieces.as_mut().ok_or(BROKEN)?;
                pieces.extend_from_slice(payload);
                if fin {
                    let payload = self.pieces.take().unwrap_or_default();
                    out.push(Message {
                        op: self.piece_op,
                        payload,
                    });
                }
            } else if self.pieces.is_some() {
                return Err(BROKEN);
            } else if fin {
                out.push(Message {
                    op,
                    payload: payload.to_vec(),
                });
            } else {
                self.pieces = Some(payload.to_vec());
                self.piece_op = op;
            }
        }
        self.held.drain(..from);
        Ok(out)
    }

    /// Whether a frame or a message in pieces was begun and not ended.
    pub fn partial(&self) -> bool {
        !self.held.is_empty() || self.pieces.is_some()
    }
}

/// The fixed reason of the text on the error channel.
pub fn error_reason(text: &str) -> &'static str {
    if text.to_ascii_lowercase().contains("connection refused") {
        reasons::REFUSED
    } else {
        reasons::UNREACHABLE
    }
}

/// The socket after the upgrade, or a stand-in of a test.
pub type Wire = Box<dyn Duplex>;

/// The upgrade to a stream of the port of the pod. The answer must name the protocol and carry the accept of our key.
async fn upgrade(socket: &str, namespace: &str, pod: &str, port: i64) -> Result<Wire, &'static str> {
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|_| reasons::UPGRADE)?;
    let key = js::base64_encode(&random);
    let digest = aws_lc_rs::digest::digest(
        &aws_lc_rs::digest::SHA1_FOR_LEGACY_USE_ONLY,
        format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(),
    );
    let accept = js::base64_encode(digest.as_ref());
    let stream = UnixStream::connect(socket).await.map_err(|_| reasons::PROXY_GONE)?;
    let (mut send, connection) = hyper::client::conn::http1::handshake::<_, Empty<Bytes>>(TokioIo::new(stream))
        .await
        .map_err(|_| reasons::PROXY_GONE)?;
    let path = format!(
        "/api/v1/namespaces/{}/pods/{}/portforward?ports={port}",
        js::encode_uri_component(namespace),
        js::encode_uri_component(pod)
    );
    let request = hyper::Request::get(path)
        .header("host", "localhost")
        .header("connection", "Upgrade")
        .header("upgrade", "websocket")
        .header("sec-websocket-version", "13")
        .header("sec-websocket-key", key)
        .header("sec-websocket-protocol", PROTOCOL)
        .body(Empty::new())
        .map_err(|_| reasons::PROXY_GONE)?;
    let answer = async {
        let response = send.send_request(request).await.map_err(|_| reasons::PROXY_GONE)?;
        let status = response.status().as_u16();
        if status != 101 {
            return Err(status_reason(status).unwrap_or(reasons::UPGRADE));
        }
        let header = |name: &str| {
            let values: Vec<&[u8]> = response.headers().get_all(name).iter().map(|v| v.as_bytes()).collect();
            values.join(&b", "[..])
        };
        // What Node takes for an upgrade: else it is a plain answer of that status.
        let switches = header("connection")
            .split(|byte| *byte == b',')
            .any(|token| token.trim_ascii().eq_ignore_ascii_case(b"upgrade"));
        if !switches || !response.headers().contains_key("upgrade") {
            return Err(reasons::ANSWER);
        }
        if header("sec-websocket-protocol") != PROTOCOL.as_bytes()
            || header("sec-websocket-accept") != accept.as_bytes()
        {
            return Err(reasons::UPGRADE);
        }
        let upgraded = hyper::upgrade::on(response).await.map_err(|_| reasons::UPGRADE)?;
        Ok(Box::new(TokioIo::new(upgraded)) as Wire)
    };
    let connection = connection.with_upgrades();
    tokio::pin!(connection, answer);
    tokio::select! {
        biased;
        answered = &mut answer => answered,
        _ = &mut connection => answer.await,
    }
}

#[derive(Default)]
struct State {
    reason: Option<&'static str>,
    destroyed: bool,
    /// The socket is gone, or there never was one.
    gone: bool,
    input_ended: bool,
    output_ended: bool,
}

struct Shared {
    state: Mutex<State>,
    connected: watch::Sender<bool>,
    destroy: watch::Sender<bool>,
    exited: watch::Sender<bool>,
    closed: watch::Sender<bool>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Closed once it is gone and its user is done with it.
    fn settle(&self, state: &State) {
        if state.gone && (state.destroyed || state.reason.is_some() || state.input_ended && state.output_ended) {
            self.closed.send_replace(true);
        }
    }

    fn set(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state();
        change(&mut state);
        self.settle(&state);
    }

    fn gone(&self) {
        self.set(|state| state.gone = true);
        self.exited.send_replace(true);
    }

    fn destroy(&self) {
        self.set(|state| state.destroyed = true);
        self.destroy.send_replace(true);
    }

    /// The reason unless one is there already.
    fn say(&self, reason: &'static str) {
        self.set(|state| _ = state.reason.get_or_insert(reason));
    }

    /// Why a read or a write fails now.
    fn broken_by(&self) -> Option<io::Error> {
        let state = self.state();
        match state.reason {
            Some(reason) => Some(io::Error::other(reason)),
            None => state.destroyed.then(|| io::Error::other("the stream was destroyed")),
        }
    }
}

/// A stream to the port of a pod, given at once: it waits for its far end, and what is written meanwhile waits too. The
/// end of what is written does not close it (the protocol has no half close): it stays open until the far end closes or
/// it is destroyed. A stream that fails, not destroyed by its user, fails a read and a write with a fixed text.
/// Destroying or dropping it sends a close and ends the socket, at once or after `CLOSE_GRACE`.
pub struct PodStream {
    io: DuplexStream,
    shared: Arc<Shared>,
}

/// What the owner keeps of a stream that it gave away.
#[derive(Clone)]
pub struct PodHandle(Arc<Shared>);

/// Tells that the stream is gone, also when its task is given up with its runtime.
struct Gone(Arc<Shared>);

impl Drop for Gone {
    fn drop(&mut self) {
        self.0.gone();
    }
}

impl PodStream {
    /// The stream to a port of a pod through the kubectl proxy on `socket`.
    pub fn open(socket: &str, place: &Place) -> PodStream {
        let (socket, place) = (socket.to_owned(), place.clone());
        PodStream::over(STREAM_OPEN, async move {
            let (pod, port) = find_pod(&socket, &place, STREAM_OPEN, None).await?;
            upgrade(&socket, &place.namespace, &pod, port).await
        })
    }

    /// A stream over the socket that `connect` gives within `limit`.
    pub fn over(
        limit: Duration,
        connect: impl Future<Output = Result<Wire, &'static str>> + Send + 'static,
    ) -> PodStream {
        let (io, far) = tokio::io::duplex(MAX_SEND);
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            connected: watch::channel(false).0,
            destroy: watch::channel(false).0,
            exited: watch::channel(false).0,
            closed: watch::channel(false).0,
        });
        let gone = Gone(shared.clone());
        tokio::spawn(run(far, limit, connect, gone));
        PodStream { io, shared }
    }

    pub fn handle(&self) -> PodHandle {
        PodHandle(self.shared.clone())
    }
}

impl Drop for PodStream {
    fn drop(&mut self) {
        self.shared.destroy();
    }
}

impl AsyncRead for PodStream {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        if let Some(error) = self.shared.broken_by() {
            return Poll::Ready(Err(error));
        }
        let before = buf.filled().len();
        let read = ready!(Pin::new(&mut self.io).poll_read(cx, buf));
        // The task says why before it lets go of its end, which reads as an end here.
        if buf.filled().len() == before && buf.remaining() > 0 {
            if let Some(error) = self.shared.broken_by() {
                return Poll::Ready(Err(error));
            }
            self.shared.set(|state| state.output_ended = true);
        }
        Poll::Ready(read)
    }
}

impl AsyncWrite for PodStream {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, data: &[u8]) -> Poll<io::Result<usize>> {
        if let Some(error) = self.shared.broken_by() {
            return Poll::Ready(Err(error));
        }
        match ready!(Pin::new(&mut self.io).poll_write(cx, data)) {
            // After a whole end what is written is dropped.
            Err(_) => Poll::Ready(self.shared.broken_by().map_or(Ok(data.len()), Err)),
            written => Poll::Ready(written),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.shared.set(|state| state.input_ended = true);
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}

impl PodHandle {
    /// Waits until the stream is up; false when it ends without ever being so.
    pub async fn connected(&self) -> bool {
        let (mut up, mut exited) = (self.0.connected.subscribe(), self.0.exited.subscribe());
        tokio::select! {
            biased;
            up = up.wait_for(|up| *up) => up.is_ok(),
            _ = exited.wait_for(|exited| *exited) => *self.0.connected.borrow(),
        }
    }
}

impl StreamEnd for PodHandle {
    fn destroy(&self) {
        self.0.destroy();
    }

    fn exited(&self) -> Boxed<'_, Option<String>> {
        Box::pin(async move {
            // The sender is here as well.
            self.0.exited.subscribe().wait_for(|exited| *exited).await.ok();
            self.0.state().reason.map(str::to_owned)
        })
    }

    fn closed(&self) -> Boxed<'_, ()> {
        Box::pin(async move {
            self.0.closed.subscribe().wait_for(|closed| *closed).await.ok();
        })
    }

    fn broken(&self) -> Boxed<'_, ()> {
        Box::pin(async move {
            self.closed().await;
            let whole = {
                let state = self.0.state();
                state.reason.is_none() && !state.destroyed
            };
            if whole {
                std::future::pending::<()>().await;
            }
        })
    }
}

impl RouteStream for PodStream {
    fn handle(&self) -> Arc<dyn StreamEnd> {
        Arc::new(self.handle())
    }
}

/// The bytes that wait to be written.
#[derive(Default)]
struct Queue {
    bytes: Vec<u8>,
    sent: usize,
}

impl Queue {
    fn waiting(&self) -> &[u8] {
        &self.bytes[self.sent..]
    }

    fn len(&self) -> usize {
        self.bytes.len() - self.sent
    }

    fn add(&mut self, more: &[u8]) {
        self.bytes.drain(..self.sent);
        self.sent = 0;
        self.bytes.extend_from_slice(more);
    }

    fn wrote(&mut self, n: usize) {
        self.sent += n;
        if self.sent == self.bytes.len() {
            *self = Queue::default();
        }
    }

    fn frame(&mut self, op: u8, payload: &[u8]) -> Result<(), &'static str> {
        let mut mask = [0; 4];
        getrandom::fill(&mut mask).map_err(|_| reasons::PROXY_GONE)?;
        self.add(&client_frame(op, payload, mask));
        Ok(())
    }
}

/// What the messages of the server leave.
#[derive(Default)]
struct Session {
    reader: FrameReader,
    /// For the socket.
    out: Queue,
    /// For the user.
    back: Queue,
    /// The payload of the latest ping that is not answered yet.
    ping: Option<Vec<u8>>,
    header: [usize; 2],
    error_text: String,
    error_units: usize,
    /// The server sent its close.
    closing: Option<Instant>,
}

impl Session {
    /// Answers the latest ping, unless more than `PONG_CAP` bytes wait to be sent: then the drain answers it.
    fn pong(&mut self) -> Result<(), &'static str> {
        if self.closing.is_none()
            && self.out.len() <= PONG_CAP
            && let Some(payload) = self.ping.take()
        {
            self.out.frame(10, &payload)?;
        }
        Ok(())
    }

    /// What the user wrote, as one message of the data channel.
    fn send(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        let mut data = vec![DATA];
        data.extend_from_slice(bytes);
        self.out.frame(2, &data)
    }

    fn take(&mut self, chunk: &[u8]) -> Result<(), &'static str> {
        for message in self.reader.push(chunk)? {
            self.message(message)?;
        }
        Ok(())
    }

    fn message(&mut self, Message { op, payload }: Message) -> Result<(), &'static str> {
        if op == 9 {
            self.ping = Some(payload);
            return self.pong();
        }
        if op == 8 {
            // The close is answered with one of ours, and the socket is dropped if the server does not end it.
            if self.closing.is_none() {
                self.closing = Some(Instant::now() + CLOSE_GRACE);
                self.out.frame(8, &[])?;
            }
            return Ok(());
        }
        let (2, Some((&channel, mut body))) = (op, payload.split_first()) else {
            return Ok(());
        };
        if channel != DATA && channel != ERRORS {
            return Err(reasons::PROTOCOL);
        }
        let seen = &mut self.header[usize::from(channel)];
        let skip = (2 - *seen).min(body.len());
        *seen += skip;
        body = &body[skip..];
        if body.is_empty() {
            return Ok(());
        }
        if channel == DATA {
            self.back.add(body);
        } else if self.error_units < ERROR_CAP {
            let text = String::from_utf8_lossy(body);
            let text = js::slice(&text, 0, Some(ERROR_CAP as i64));
            self.error_units += js::len(&text);
            self.error_text.push_str(&text);
        }
        Ok(())
    }

    fn said(&self, shared: &Shared) {
        if !self.error_text.is_empty() {
            shared.say(error_reason(&self.error_text));
        }
    }
}

/// Ends when the stream is destroyed; the sender lives as long as the task.
async fn until_destroyed(destroy: &mut watch::Receiver<bool>) {
    destroy.wait_for(|destroy| *destroy).await.ok();
}

async fn at(time: Option<Instant>) {
    match time {
        Some(time) => tokio::time::sleep_until(time).await,
        None => std::future::pending().await,
    }
}

async fn run(
    far: DuplexStream,
    limit: Duration,
    connect: impl Future<Output = Result<Wire, &'static str>> + Send,
    gone: Gone,
) {
    let shared = gone.0.clone();
    let mut destroy = shared.destroy.subscribe();
    let wire = tokio::select! {
        biased;
        () = until_destroyed(&mut destroy) => return,
        wire = caught(connect) => wire,
        () = tokio::time::sleep(limit) => Err(reasons::SLOW),
    };
    let wire = match wire {
        Ok(wire) => wire,
        // Said before `far` is dropped, so that the user never takes it for an end.
        Err(reason) => return shared.say(reason),
    };
    shared.connected.send_replace(true);
    pump(wire, far, gone).await;
}

/// `connect`, with a panic in it as a failure without a reason of its own, which `reasonOf` of Node gives as a proxy
/// that does not answer. Without this the stream would read as one that ended well.
async fn caught(connect: impl Future<Output = Result<Wire, &'static str>>) -> Result<Wire, &'static str> {
    let mut connect = std::pin::pin!(connect);
    std::future::poll_fn(|cx| {
        // Nothing of `connect` is looked at again after a panic.
        catch_unwind(AssertUnwindSafe(|| connect.as_mut().poll(cx))).unwrap_or(Poll::Ready(Err(reasons::PROXY_GONE)))
    })
    .await
}

async fn pump(wire: Wire, far: DuplexStream, gone: Gone) {
    let shared = gone.0.clone();
    let (mut from_wire, mut to_wire) = tokio::io::split(wire);
    let (mut from_user, mut to_user) = tokio::io::split(far);
    let mut destroy = shared.destroy.subscribe();
    let mut session = Session::default();
    let mut wire_bytes = vec![0; MAX_SEND];
    let mut user_bytes = vec![0; MAX_SEND];
    let (mut user_ended, mut shut, mut write_broken) = (false, false, false);
    // Set by a destroy: the close is on its way, and nothing more is for the user.
    let mut leaving: Option<Instant> = None;
    let failed = loop {
        if session.closing.or(leaving).is_some() && session.out.len() == 0 && !shut {
            shut = true;
            let _ = to_wire.shutdown().await;
        }
        let ending = session.closing.is_some() || leaving.is_some();
        let step = tokio::select! {
            biased;
            () = until_destroyed(&mut destroy), if leaving.is_none() => {
                leaving = Some(Instant::now() + CLOSE_GRACE);
                session.back = Queue::default();
                if session.closing.is_none() {
                    // What was written before the destroy, and is not read yet, goes ahead of the close: one read
                    // takes all that the pipe to the user holds.
                    let last = if user_ended || write_broken {
                        Ok(())
                    } else {
                        let read = tokio::task::unconstrained(from_user.read(&mut user_bytes));
                        match tokio::time::timeout(Duration::ZERO, read).await {
                            Ok(Ok(n @ 1..)) => session.send(&user_bytes[..n]),
                            _ => Ok(()),
                        }
                    };
                    last.and_then(|()| session.out.frame(8, &[0x03, 0xe8]))
                } else {
                    Ok(())
                }
            }
            () = at(leaving.or(session.closing)) => break None,
            written = to_wire.write(session.out.waiting()), if session.out.len() > 0 && !write_broken => {
                match written {
                    Ok(n @ 1..) => {
                        session.out.wrote(n);
                        let _ = to_wire.flush().await;
                        if session.out.len() == 0 { session.pong() } else { Ok(()) }
                    }
                    // What the server sent is still read: it can say why.
                    _ => {
                        write_broken = true;
                        session.out = Queue::default();
                        Ok(())
                    }
                }
            }
            read = from_wire.read(&mut wire_bytes), if session.back.len() == 0 => {
                match read {
                    // After a destroy nothing more is for the user, and only the end of the socket is waited for.
                    Ok(1..) if leaving.is_some() => Ok(()),
                    Ok(n @ 1..) => session.take(&wire_bytes[..n]),
                    _ => break None,
                }
            }
            written = to_user.write(session.back.waiting()), if session.back.len() > 0 => {
                // A user that went is told by `destroy`.
                match written {
                    Ok(n) => session.back.wrote(n),
                    Err(_) => session.back = Queue::default(),
                }
                Ok(())
            }
            read = from_user.read(&mut user_bytes), if session.out.len() == 0 && !user_ended && !ending && !write_broken => {
                match read {
                    Ok(n @ 1..) => session.send(&user_bytes[..n]),
                    _ => {
                        user_ended = true;
                        Ok(())
                    }
                }
            }
        };
        if let Err(reason) = step {
            break Some(reason);
        }
    };
    if let Some(reason) = failed {
        // As `fail`: nothing for a stream its user destroyed.
        if leaving.is_none() {
            shared.say(reason);
        }
        return;
    }
    session.said(&shared);
    // A socket that closes in the middle of a frame, or of a message in pieces, broke the protocol.
    let destroyed = shared.state().destroyed;
    if !destroyed && session.reader.partial() {
        shared.say(reasons::PROTOCOL);
    }
    drop((from_wire, to_wire));
    drop(gone);
    if shared.broken_by().is_some() {
        return;
    }
    // A whole end: what came is still given, and what is written meanwhile is dropped.
    let give = async {
        let _ = to_user.write_all(session.back.waiting()).await;
        let _ = to_user.shutdown().await;
    };
    let drain = async {
        while matches!(from_user.read(&mut user_bytes).await, Ok(1..)) {}
        std::future::pending::<()>().await;
    };
    tokio::select! {
        biased;
        () = until_destroyed(&mut destroy) => {}
        () = give => {}
        () = drain => {}
    }
}
