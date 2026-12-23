//! A stand-in for kubectl proxy on a socket file in front of an API server, as test/fixtures/fake-kube-api.js: GET of
//! services, pods and lists of pods from the objects given, and the port-forward of a pod as a WebSocket of
//! v4.channel.k8s.io whose far end is a TCP port on 127.0.0.1, or a behaviour of the test. The modes are those of the
//! JavaScript file.

#![allow(dead_code)]

use ksp_base::allowlist::group_places;
use ksp_base::js;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::unix::OwnedWriteHalf;
use tokio::net::{TcpStream, UnixListener, UnixStream};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

#[derive(Default)]
pub struct State {
    pub mode: String,
    pub requests: Vec<String>,
    /// Whether the client sent a close, for each stream.
    pub closed: Vec<bool>,
    pub pongs: Vec<String>,
    pub closes: Vec<Vec<u8>>,
    pub unmasked: bool,
    /// A close of the client is noted and not answered, as a far end that hangs.
    pub deaf: bool,
}

#[derive(Clone, Default)]
pub struct Objects {
    /// An API path (with the query) to the status and the body.
    pub objects: HashMap<String, (u16, String)>,
    /// A pod port to the port of this machine behind it.
    pub ports: HashMap<u16, u16>,
    /// As `--accept-paths`: a path that none matches is 403.
    pub accept: Option<Vec<String>>,
    /// As `--reject-methods`.
    pub reject: Option<String>,
}

impl Objects {
    pub fn with(mut self, path: &str, status: u16, body: Value) -> Objects {
        let body = body.as_str().map_or_else(|| js::stringify(&body), str::to_owned);
        self.objects.insert(path.to_owned(), (status, body));
        self
    }
}

pub struct Api {
    pub state: Arc<Mutex<State>>,
    task: tokio::task::JoinHandle<()>,
}

impl Api {
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
}

impl Drop for Api {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Serves on the socket file, which it makes anew.
pub fn serve(socket: &str, objects: Objects, mode: &str) -> Api {
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket).expect("the socket");
    let state = Arc::new(Mutex::new(State {
        mode: mode.to_owned(),
        ..State::default()
    }));
    let task = tokio::spawn(accept(listener, objects, state.clone()));
    Api { state, task }
}

pub async fn accept(listener: UnixListener, objects: Objects, state: Arc<Mutex<State>>) {
    // Dropped with this task: every connection ends with it.
    let mut connections = JoinSet::new();
    loop {
        let (socket, _) = listener.accept().await.expect("a connection");
        connections.spawn(connection(socket, objects.clone(), state.clone()));
    }
}

async fn connection(mut socket: UnixStream, objects: Objects, state: Arc<Mutex<State>>) {
    let mut head = Vec::new();
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let mut some = [0; 1024];
        match socket.read(&mut some).await {
            Ok(0) | Err(_) => return,
            Ok(n) => head.extend_from_slice(&some[..n]),
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (method, url) = (first.next().unwrap_or_default(), first.next().unwrap_or_default());
    let headers: HashMap<String, String> = lines
        .filter_map(|line| line.split_once(": "))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.to_owned()))
        .collect();
    let header = |name: &str| headers.get(name).map_or("", String::as_str);
    let path = url.split('?').next().unwrap_or_default();
    let matches = |pattern: &String, text: &str| group_places(pattern, text).is_some();
    let refused = objects
        .accept
        .as_ref()
        .is_some_and(|accept| !accept.iter().any(|re| matches(re, path)))
        || objects.reject.as_ref().is_some_and(|re| matches(re, method))
        || header("host") != "localhost";
    let upgrade = headers.contains_key("upgrade");
    {
        let mut state = state.lock().unwrap();
        state.requests.push(if upgrade {
            format!("UPGRADE {url} {}", header("sec-websocket-protocol"))
        } else {
            format!("{method} {url} {}", header("host"))
        });
    }
    let plain = |status: u16, body: &str| {
        format!(
            "HTTP/1.1 {status} x\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    };
    let mode = state.lock().unwrap().mode.clone();
    let answer = if refused || (upgrade && mode == "deny") {
        Some(plain(403, "Forbidden\n"))
    } else if upgrade && mode == "plain" {
        Some(plain(200, "ok"))
    } else if upgrade {
        None
    } else {
        Some(match objects.objects.get(url) {
            Some((status, body)) => plain(*status, body),
            None => plain(404, "{\"kind\":\"Status\"}"),
        })
    };
    if let Some(answer) = answer {
        let _ = socket.write_all(answer.as_bytes()).await;
        let _ = socket.shutdown().await;
        return;
    }
    let port: u16 = url
        .split_once("ports=")
        .and_then(|(_, port)| port.parse().ok())
        .unwrap_or_default();
    let key = if mode == "badaccept" {
        "x"
    } else {
        header("sec-websocket-key")
    };
    let digest = aws_lc_rs::digest::digest(
        &aws_lc_rs::digest::SHA1_FOR_LEGACY_USE_ONLY,
        format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(),
    );
    let accept = js::base64_encode(digest.as_ref());
    let protocol = if mode == "protocol" {
        "v5.channel.k8s.io"
    } else {
        "v4.channel.k8s.io"
    };
    let names = match mode.as_str() {
        "no-connection" => "Upgrade: websocket",
        "no-upgrade" => "Connection: Upgrade",
        "tokens" => "Upgrade: h2c\r\nConnection: keep-alive, UPGRADE",
        _ => "Upgrade: websocket\r\nConnection: Upgrade",
    };
    let switch = format!(
        "HTTP/1.1 101 Switching Protocols\r\n{names}\r\nSec-WebSocket-Accept: {accept}\r\nSec-WebSocket-Protocol: {protocol}\r\n\r\n"
    )
    .into_bytes();
    if mode == "silent" {
        // Nothing is answered, and the socket stays until the client goes.
        let mut some = [0; 64];
        while !matches!(socket.read(&mut some).await, Ok(0) | Err(_)) {}
        return;
    }
    stream(socket, switch, port, mode, objects, state).await;
}

pub fn server_frame(op: u8, payload: &[u8]) -> Vec<u8> {
    let len = payload.len();
    let mut out = vec![0x80 | op];
    if len < 126 {
        out.push(len as u8);
    } else if len < 65536 {
        out.push(126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(payload);
    out
}

pub fn channel(number: u8, data: &[u8]) -> Vec<u8> {
    let mut payload = vec![number];
    payload.extend_from_slice(data);
    server_frame(2, &payload)
}

fn port_header(port: u16) -> Vec<u8> {
    let bytes = port.to_le_bytes();
    [channel(0, &bytes), channel(1, &bytes)].concat()
}

/// A frame of a client: the op code, the unmasked payload, whether it was masked.
pub struct Frame {
    pub op: u8,
    pub payload: Vec<u8>,
    pub masked: bool,
}

/// The client frames of a buffer, and what is left.
pub fn client_frames(buffer: &[u8]) -> (Vec<Frame>, Vec<u8>) {
    let mut frames = Vec::new();
    let mut rest = buffer;
    while rest.len() >= 2 {
        let mut len = usize::from(rest[1] & 0x7f);
        let mut at = 2;
        if len == 126 {
            if rest.len() < 4 {
                break;
            }
            len = usize::from(u16::from_be_bytes([rest[2], rest[3]]));
            at = 4;
        } else if len == 127 {
            if rest.len() < 10 {
                break;
            }
            len = u64::from_be_bytes(rest[2..10].try_into().unwrap()) as usize;
            at = 10;
        }
        if rest.len() < at + 4 + len {
            break;
        }
        let mask = &rest[at..at + 4];
        let payload = rest[at + 4..at + 4 + len]
            .iter()
            .enumerate()
            .map(|(i, byte)| byte ^ mask[i & 3])
            .collect();
        frames.push(Frame {
            op: rest[0] & 0x0f,
            payload,
            masked: rest[1] & 0x80 != 0,
        });
        rest = &rest[at + 4 + len..];
    }
    (frames, rest.to_vec())
}

enum Send {
    Bytes(Vec<u8>),
    End,
}

async fn writer(mut half: OwnedWriteHalf, mut from: mpsc::UnboundedReceiver<Send>, split: bool) {
    while let Some(next) = from.recv().await {
        match next {
            Send::Bytes(bytes) if split => {
                for byte in bytes.chunks(1) {
                    if half.write_all(byte).await.is_err() {
                        return;
                    }
                    tokio::task::yield_now().await;
                }
            }
            Send::Bytes(bytes) => {
                if half.write_all(&bytes).await.is_err() {
                    return;
                }
            }
            Send::End => {
                let _ = half.shutdown().await;
                return;
            }
        }
    }
    // Nothing more to send: the write half stays open while the connection lives.
    std::future::pending::<()>().await;
}

async fn stream(
    socket: UnixStream,
    switch: Vec<u8>,
    port: u16,
    mode: String,
    objects: Objects,
    state: Arc<Mutex<State>>,
) {
    let number = {
        let mut state = state.lock().unwrap();
        state.closed.push(false);
        state.closed.len() - 1
    };
    let (mut read, mut write) = socket.into_split();
    if mode == "stall" {
        let _ = write.write_all(&[switch, port_header(port)].concat()).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        return;
    }
    let (send, from) = mpsc::unbounded_channel();
    let mut tasks = JoinSet::new();
    tasks.spawn(writer(write, from, mode == "split"));
    let bytes = |bytes: Vec<u8>| {
        let _ = send.send(Send::Bytes(bytes));
    };
    let close = || server_frame(8, &[0x03, 0xe8]);
    match mode.as_str() {
        "late" => bytes(switch),
        "garbage" => bytes([switch, vec![0x82, 0x81, 1, 2, 3, 4, 5]].concat()),
        "ping" => bytes(
            [
                switch,
                server_frame(9, b"hi"),
                server_frame(1, b"text"),
                server_frame(2, b""),
                port_header(port),
            ]
            .concat(),
        ),
        "channel3" => bytes([switch, port_header(port), channel(3, b"x")].concat()),
        _ => {
            bytes(switch);
            bytes(port_header(port));
        }
    }
    // What the client sends on the data channel goes to the far end.
    let (to_far, mut for_far) = mpsc::unbounded_channel::<Vec<u8>>();
    let echoes = ["forward", "split", "late", "ping", "tokens"].contains(&mode.as_str());
    let late = mode == "late";
    let far_send = send.clone();
    let far_port = objects.ports.get(&port).copied().unwrap_or(1);
    if echoes {
        tasks.spawn(async move {
            // In 'late' mode nothing reaches the far end before the port header is sent, as on a real server.
            if late {
                tokio::time::sleep(Duration::from_millis(30)).await;
                let _ = far_send.send(Send::Bytes(port_header(port)));
            }
            let Ok(far) = TcpStream::connect(("127.0.0.1", far_port)).await else {
                return;
            };
            let (mut read, mut write) = far.into_split();
            let mut some = vec![0; 65536];
            loop {
                tokio::select! {
                    n = read.read(&mut some) => match n {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let _ = far_send.send(Send::Bytes(channel(0, &some[..n])));
                        }
                    },
                    Some(data) = for_far.recv() => {
                        if write.write_all(&data).await.is_err() {
                            break;
                        }
                    }
                }
            }
            let _ = far_send.send(Send::Bytes(server_frame(8, &[0x03, 0xe8])));
            let _ = far_send.send(Send::End);
        });
    }
    let timed = send.clone();
    match mode.as_str() {
        "closer" => {
            tasks.spawn(async move {
                tokio::time::sleep(Duration::from_millis(20)).await;
                let _ = timed.send(Send::Bytes(close()));
                std::future::pending::<()>().await;
            });
        }
        "bare" => {
            tasks.spawn(async move {
                tokio::time::sleep(Duration::from_millis(20)).await;
                let _ = timed.send(Send::Bytes(channel(
                    1,
                    b"dial tcp4 127.0.0.1:1: connect: connection refused",
                )));
                let _ = timed.send(Send::End);
                std::future::pending::<()>().await;
            });
        }
        "refused" => {
            tasks.spawn(async move {
                tokio::time::sleep(Duration::from_millis(20)).await;
                let text = format!(
                    "error forwarding port {port} to pod 0123abcd, uid : failed to connect to localhost:{port} inside namespace \"/var/run/netns/cni-x\": connect: connection refused"
                );
                let _ = timed.send(Send::Bytes(channel(1, text.as_bytes())));
                let _ = timed.send(Send::Bytes(close()));
                let _ = timed.send(Send::End);
                std::future::pending::<()>().await;
            });
        }
        _ => {}
    }
    let mut buffer = Vec::new();
    let mut some = vec![0; 65536];
    loop {
        match read.read(&mut some).await {
            Ok(0) | Err(_) => {
                // A deaf far end keeps its side open.
                if state.lock().unwrap().deaf {
                    std::future::pending::<()>().await;
                }
                return;
            }
            Ok(n) => buffer.extend_from_slice(&some[..n]),
        }
        let (frames, rest) = client_frames(&buffer);
        buffer = rest;
        for frame in frames {
            let mut state = state.lock().unwrap();
            state.unmasked |= !frame.masked;
            match frame.op {
                8 => {
                    state.closed[number] = true;
                    if !state.deaf {
                        state.closes.push(frame.payload);
                        let _ = send.send(Send::End);
                    }
                }
                10 => state.pongs.push(String::from_utf8_lossy(&frame.payload).into_owned()),
                2 if frame.payload.first() == Some(&0) => {
                    let _ = to_far.send(frame.payload[1..].to_vec());
                }
                _ => {}
            }
        }
    }
}
