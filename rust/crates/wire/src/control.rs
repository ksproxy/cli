//! The private socket of `ksproxy start` for the owner's own commands (src/control.js). It is not the call socket:
//! nothing of the agent's side uses this file.

use crate::unix::{Incoming, NoLine, PIECE, Private, Server, gone, hang_up};
use ksp_base::traits::{Boxed, Stop, stopped};
use ksp_base::{checks, js};
use serde_json::json;
use std::io::{Read, Write};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::UnixStream;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

#[cfg(test)]
mod tests;

/// The longest request line.
pub const MAX_CONTROL_REQUEST_BYTES: usize = 1024;
/// The longest line of an answer.
pub const MAX_CONTROL_LINE_BYTES: usize = 16_384;
/// The most connections at once.
pub const MAX_CONTROL_CONNECTIONS: usize = 8;
/// How long a connection may take for its request, and for reading what is left at the end.
pub const REQUEST_TIMEOUT: Duration = Duration::from_millis(5000);

/// One message of an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// The start waits for the passphrase of the store.
    Wait,
    /// The address of a browser login.
    Login(String),
    Line(String),
    Error(String),
    /// The end of the answer, and whether all is well.
    End(bool),
}

impl Message {
    fn line(&self) -> String {
        let value = match self {
            Message::Wait => json!({"wait": "passphrase"}),
            Message::Login(address) => json!({"login": address}),
            Message::Line(text) => json!({"line": text}),
            Message::Error(text) => json!({"error": text}),
            Message::End(well) => json!({"end": i32::from(!well)}),
        };
        js::stringify(&value) + "\n"
    }

    // The message of one answer line, or None when the line is not one of the five shapes.
    fn read(line: &str) -> Option<Message> {
        let value = js::parse(line).ok()?;
        let object = value.as_object().filter(|object| object.len() == 1)?;
        let (key, value) = object.iter().next()?;
        let text = || value.as_str().map(str::to_owned);
        match key.as_str() {
            "wait" => (value == "passphrase").then_some(Message::Wait),
            "end" => match value.as_f64()? {
                0.0 => Some(Message::End(true)),
                1.0 => Some(Message::End(false)),
                _ => None,
            },
            "login" => text().map(Message::Login),
            "line" => text().map(Message::Line),
            "error" => text().map(Message::Error),
            _ => None,
        }
    }
}

/// Sends messages to the client of one request.
#[derive(Clone)]
pub struct ControlSend(mpsc::UnboundedSender<String>, Stop);

impl ControlSend {
    /// False when the message was not sent: it is over the limit, the client is gone or the server closes. It never
    /// waits. What was taken is written also when the server closes right after.
    pub fn send(&self, message: &Message) -> bool {
        let line = message.line();
        !*self.1.borrow() && line.len() <= MAX_CONTROL_LINE_BYTES && self.0.send(line).is_ok()
    }
}

/// What answers a request to reconnect the target of this name: it sends its messages, and the signal is that of the
/// stop of the session. When it fails, the answer ends with 1.
pub type Handle = Arc<dyn Fn(String, ControlSend, Stop) -> Boxed<'static, ()> + Send + Sync>;

// The name of a request line that is exactly { "reconnect": NAME }.
fn request_name(line: &str) -> Option<String> {
    let request = js::parse(line).ok()?;
    let request = request.as_object().filter(|request| request.len() == 1)?;
    let name = request.get("reconnect")?.as_str()?;
    checks::is_target_name(name).then(|| name.to_owned())
}

// One connection, until all is written or the server closes. At a close what was taken for the client is still written,
// as Node has written it by then.
async fn serve(mut stream: UnixStream, handle: Handle, stop: Stop, limit: Duration) {
    let (send, mut lines) = mpsc::unbounded_channel();
    let mut out = Vec::new();
    let send = ControlSend(send, stop.clone());
    let all_written = tokio::select! {
        biased;
        () = stopped(stop.clone()) => None,
        all = converse(&mut stream, handle, send, stop, limit, &mut lines, &mut out) => Some(all),
    };
    match all_written {
        Some(true) => hang_up(stream).await,
        Some(false) => {}
        None => write_at_close(stream, lines, out),
    }
}

// One request line within the time limit, then the messages of the handler. What follows the first line is ignored.
// True once all is written; a client that does not read is dropped `limit` after the end.
async fn converse(
    stream: &mut UnixStream,
    handle: Handle,
    send: ControlSend,
    stop: Stop,
    limit: Duration,
    lines: &mut mpsc::UnboundedReceiver<String>,
    out: &mut Vec<u8>,
) -> bool {
    let (mut incoming, mut buffer) = (Incoming::default(), vec![0; PIECE]);
    let reading = incoming.line(
        stream,
        &mut buffer,
        MAX_CONTROL_REQUEST_BYTES,
        MAX_CONTROL_REQUEST_BYTES,
    );
    let name = match tokio::time::timeout(limit, reading).await {
        Err(_) | Ok(Err(NoLine::Ended)) => return false,
        Ok(Err(NoLine::TooLong)) => None,
        Ok(Ok(line)) => request_name(&line),
    };
    // The handler has a task of its own: it goes on when its client leaves and when the server closes.
    let mut work = tokio::spawn(async move {
        match name {
            Some(name) => handle(name, send, stop).await,
            None => {
                send.send(&Message::Error("the request could not be read".into()));
            }
        }
    });
    let (mut reader, mut writer) = stream.split();
    // Whether the handler ended, and every line that it sent was taken.
    let (mut ended, mut drained, mut failed) = (false, false, false);
    let mut late = pin!(tokio::time::sleep(limit));
    while !ended || !drained || !out.is_empty() {
        tokio::select! {
            biased;
            line = lines.recv(), if !drained => match line {
                Some(line) => out.extend_from_slice(line.as_bytes()),
                None => drained = true,
            },
            done = &mut work, if !ended => {
                // What it sent is written; what a copy of its sender sends from now on is not.
                lines.close();
                (ended, failed) = (true, done.is_err());
                late.as_mut().reset(tokio::time::Instant::now() + limit);
            }
            wrote = writer.write(out), if !out.is_empty() => {
                let Ok(count @ 1..) = wrote else {
                    return false;
                };
                out.drain(..count);
            }
            () = &mut late, if ended => return false,
            // A client that ends its side ends the connection: later messages are not sent, as `send` says.
            () = gone(&mut reader), if !ended => return false,
        }
        if ended && drained && std::mem::take(&mut failed) {
            out.extend_from_slice(Message::End(false).line().as_bytes());
        }
    }
    true
}

// Writes what the socket takes at once and closes: what it has no room for is lost, as at the close of Node.
fn write_at_close(stream: UnixStream, mut lines: mpsc::UnboundedReceiver<String>, mut out: Vec<u8>) {
    lines.close();
    while let Ok(line) = lines.try_recv() {
        out.extend_from_slice(line.as_bytes());
    }
    // As a plain socket, which does not wait either: it is asked without the word of the runtime that it has room.
    let Ok(mut stream) = stream.into_std() else {
        return;
    };
    let mut rest = out.as_slice();
    while let Ok(count @ 1..) = stream.write(rest) {
        rest = rest.get(count..).unwrap_or_default();
    }
    // What is unread at the close would break the connection for a client that did not read its answer yet.
    let mut buffer = [0; 4096];
    while stream.read(&mut buffer).is_ok_and(|read| read > 0) {}
}

async fn finish(listening: Private, mut open: JoinSet<()>, stop: watch::Sender<bool>) {
    stop.send(true).ok();
    drop(listening);
    // Each connection ends at the stop, without waiting for its client.
    while open.join_next().await.is_some() {}
}

/// The server of the control socket. Its drop ends it as `close` does, without waiting.
pub struct ControlServer(Server);

/// Listens on the socket, mode 0600; an old file there is removed first. It runs in the runtime that calls it.
pub fn start_control_server(socket: &str, handle: Handle, request_timeout: Duration) -> Result<ControlServer, String> {
    let listening = Private::listen(socket)?;
    let (stop_all, stop) = watch::channel(false);
    let serve = move |stream| serve(stream, handle.clone(), stop.clone(), request_timeout);
    let finish = move |listening, open| finish(listening, open, stop_all);
    Ok(ControlServer(Server::start(
        listening,
        MAX_CONTROL_CONNECTIONS,
        serve,
        finish,
    )))
}

impl ControlServer {
    /// Takes no new connection, tells the handlers to stop, drops every connection and removes the socket. It does not
    /// wait for the handlers.
    pub async fn close(&self) {
        self.0.close().await;
    }
}

/// How an answer ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// With its end, and whether all is well.
    End(bool),
    /// Nothing listens.
    Refused,
    /// The connection ended before the answer did, or it was ended here.
    Closed,
}

/// Asks the running start to connect the target again, and gives each message but the end to `on_message`. There is no
/// time limit: a reconnect can wait for a login. A line that is not one of the five shapes, or is too long, ends it, and
/// so does an `on_message` that gives false (the command takes the message as one it must not go on after).
pub async fn ask_control(socket: &str, name: &str, mut on_message: impl FnMut(Message) -> bool) -> Asked {
    let Ok(mut stream) = UnixStream::connect(socket).await else {
        return Asked::Refused;
    };
    let request = js::stringify(&json!({"reconnect": name})) + "\n";
    let mut goes_on = stream.write_all(request.as_bytes()).await.is_ok();
    let (mut incoming, mut buffer) = (Incoming::default(), vec![0; PIECE]);
    while goes_on {
        // A line that has no end yet at the limit is given up: with its end it would be over it.
        let line = incoming.line(
            &mut stream,
            &mut buffer,
            MAX_CONTROL_LINE_BYTES,
            MAX_CONTROL_LINE_BYTES - 1,
        );
        let message = line.await.ok().and_then(|line| Message::read(&line));
        goes_on = match message {
            Some(Message::End(well)) => return Asked::End(well),
            Some(message) => on_message(message),
            None => false,
        };
    }
    Asked::Closed
}
