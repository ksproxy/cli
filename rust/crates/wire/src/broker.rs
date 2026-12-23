//! The call socket between `ksproxy mcp` and `ksproxy start` (src/broker.js): the server of the session, and what the
//! agent's side asks it with. The limits and texts that both use are in `ksp_base::broker`.

use crate::review::ask_review;
use crate::unix::{Decoder, MAX_DEPTH, PIECE, Private, accepted, gone};
use ksp_base::broker::{Answer, CallAnswer, MAX_ANSWER_BYTES, NotSent, call_failed, call_refusal};
use ksp_base::traits::{Boxed, CallOptions, Reviewed, SessionLink, Stop, stopped};
use ksp_base::{Object, js, shared};
use serde_json::{Value, json};
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};

#[cfg(test)]
mod tests;

/// The longest request line.
pub const MAX_CALL_BYTES: usize = 256 * 1024;
/// The most connections at once; one more is closed unread.
pub const MAX_CONNECTIONS: usize = 64;
/// What the session writes as soon as it has read a call whose caller asks for it (the field `ackWaitMs`, how long it
/// waits at most). The session then runs the call only on `GO_LINE`. So exactly one side audits a call: the session
/// once it read GO, the caller (as not sent) when it sent none.
pub const ACK_LINE: &str = "{\"received\":true}\n";
/// What the caller answers while it still waits.
pub const GO_LINE: &str = "{\"go\":true}\n";
/// How much longer than its caller the session waits for GO, so that one the caller sent always arrives in time.
pub const GO_MARGIN: Duration = Duration::from_millis(5000);
/// The longest wait a caller may ask for: the longest time limit of a call and the margin of ksproxy mcp, rounded up.
pub const MAX_ACK_WAIT: Duration = Duration::from_millis(700_000);
/// At a stop, how long the session waits for the GO of a call that was acknowledged.
pub const STOP_GO_WAIT: Duration = Duration::from_millis(200);
/// How long a connection may take for its whole request, and for reading its answer.
pub const REQUEST_TIMEOUT: Duration = Duration::from_millis(5000);

fn is_call(request: &Value) -> bool {
    let is_text = |key: &str| request.get(key).is_some_and(Value::is_string);
    let seconds = request.get("timeoutSeconds").and_then(Value::as_f64);
    is_text("kind")
        && is_text("name")
        && request.get("input").is_some()
        && seconds.is_some_and(|seconds| seconds.fract() == 0.0 && (1.0..=600.0).contains(&seconds))
}

// How long the caller of a call waits at most for its acknowledgement, or None when it asks for none.
fn ack_wait_of(call: &Value) -> Option<Duration> {
    let wait = call.get("ackWaitMs")?.as_f64().filter(|wait| *wait > 0.0)?;
    Duration::try_from_secs_f64(wait / 1000.0).map_or(Some(MAX_ACK_WAIT), |wait| Some(wait.min(MAX_ACK_WAIT)))
}

// The one line that the server writes back: the answer, or a fixed refusal when it is too large.
fn answer_line(answer: &Answer) -> String {
    let line = |answer: &Answer| js::stringify(&json!({"text": answer.text, "isError": answer.is_error})) + "\n";
    let whole = line(answer);
    if whole.len() > MAX_ANSWER_BYTES {
        return line(&call_refusal(call_failed::REPLY_TOO_LARGE, None));
    }
    whole
}

// How long the last look for a GO takes: the runtime then looks at its sockets once more.
const LAST_TURN: Duration = Duration::from_millis(1);

/// What answers a call: `{ kind, name, input, timeoutSeconds, origin? }`, and the signal of the stop of the session.
pub type Handle = Arc<dyn Fn(Value, Stop) -> Boxed<'static, Answer> + Send + Sync>;

/// What the server is started with.
pub struct CallServerOptions<'a> {
    pub socket: &'a str,
    pub handle: Handle,
    pub request_timeout: Duration,
    pub go_margin: Duration,
}

// The calls that were acknowledged and wait for their GO, and whether the session stops: then none is added.
#[derive(Default)]
struct Waiting {
    stopping: bool,
    count: usize,
}

struct Shared {
    handle: Handle,
    request_timeout: Duration,
    go_margin: Duration,
    waiting: watch::Sender<Waiting>,
    // The signal of the handlers.
    stop: Stop,
    // The wait for a GO at a stop is over.
    over: Stop,
}

impl Shared {
    // None during a stop: no call is acknowledged then, so its caller audits it as not sent.
    fn wait_for_go(&self) -> Option<Place<'_>> {
        let taken = self.waiting.send_if_modified(|waiting| {
            waiting.count += usize::from(!waiting.stopping);
            !waiting.stopping
        });
        // Not `then_some`: a place that is made and not given would count itself out.
        taken.then(|| Place(self))
    }

    // Runs a call on a task of its own: it goes on when its client leaves and when the server closes.
    fn run(&self, request: &Value) -> JoinHandle<Answer> {
        let fields = ["kind", "name", "input", "timeoutSeconds", "origin"];
        let there = fields
            .iter()
            .filter_map(|key| Some(((*key).to_owned(), request.get(*key)?.clone())));
        let (call, handle, stop) = (there.collect::<Object>(), self.handle.clone(), self.stop.clone());
        tokio::spawn(async move { handle(call.into(), stop).await })
    }
}

// The place of one call that waits for its GO.
struct Place<'a>(&'a Shared);

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.0.waiting.send_modify(|waiting| waiting.count -= 1);
    }
}

// What a connection sent so far that was not used yet.
#[derive(Default)]
struct Incoming {
    decoder: Decoder,
    text: String,
}

impl Incoming {
    // Reads one more piece; false at the end of the stream.
    async fn more(&mut self, stream: &mut UnixStream, buffer: &mut [u8]) -> bool {
        let Ok(read @ 1..) = stream.read(buffer).await else {
            return false;
        };
        self.text += &self.decoder.push(buffer.get(..read).unwrap_or_default());
        true
    }

    // The request line without its end, which is taken out; None when it is too long or never ends.
    async fn line(&mut self, stream: &mut UnixStream, buffer: &mut [u8]) -> Option<String> {
        let mut seen = 0;
        loop {
            let end = self.text.get(seen..)?.find('\n').map(|end| seen + end);
            seen = self.text.len();
            if end.map_or(seen, |end| end + 1) > MAX_CALL_BYTES {
                return None;
            }
            if let Some(end) = end {
                let rest = self.text.split_off(end + 1);
                let mut line = std::mem::replace(&mut self.text, rest);
                line.pop();
                return Some(line);
            }
            if !self.more(stream, buffer).await {
                return None;
            }
        }
    }

    // Whether the next line is GO; anything else, or the end of the stream, is none.
    async fn go(&mut self, stream: &mut UnixStream, buffer: &mut [u8]) -> bool {
        loop {
            if let Some(end) = self.text.find('\n') {
                return self.text.get(..=end) == Some(GO_LINE);
            }
            if js::len(&self.text) >= GO_LINE.len() || !self.more(stream, buffer).await {
                return false;
            }
        }
    }
}

// Writes the answer and closes the connection once it is sent, without waiting for the client to close its side; a
// client that does not read is dropped after `limit`. So no connection that has had its answer keeps a place.
async fn send_and_close(mut stream: UnixStream, answer: &Answer, limit: Duration) {
    let line = answer_line(answer);
    let send = async {
        stream.write_all(line.as_bytes()).await?;
        stream.shutdown().await
    };
    tokio::time::timeout(limit, send).await.ok();
    // What is unread at the close would break the connection for a client that did not read its answer yet.
    let mut buffer = [0; 4096];
    while stream.try_read(&mut buffer).is_ok_and(|read| read > 0) {}
}

// One connection: one request line within the time limit, its GO when it asks for the acknowledgement, its answer.
async fn serve(mut stream: UnixStream, shared: Arc<Shared>) {
    let (limit, mut incoming) = (shared.request_timeout, Incoming::default());
    let mut buffer = vec![0; PIECE];
    let Ok(Some(line)) = tokio::time::timeout(limit, incoming.line(&mut stream, &mut buffer)).await else {
        return;
    };
    let Some(request) = js::parse(&line).ok().filter(is_call) else {
        return send_and_close(stream, &call_refusal(call_failed::BAD_REQUEST, None), limit).await;
    };
    let mut call = match ack_wait_of(&request) {
        None => shared.run(&request),
        Some(wait) => {
            let Some(place) = shared.wait_for_go() else {
                return;
            };
            // A client that is gone already may have sent its GO before.
            stream.write_all(ACK_LINE.as_bytes()).await.ok();
            let go = {
                let mut reading = pin!(incoming.go(&mut stream, &mut buffer));
                let come = tokio::select! {
                    biased;
                    go = &mut reading => Some(go),
                    () = tokio::time::sleep(wait + shared.go_margin) => None,
                    () = stopped(shared.over.clone()) => None,
                };
                match come {
                    Some(go) => go,
                    // One more turn of the runtime: a GO that is there already is read.
                    None => tokio::time::timeout(LAST_TURN, reading).await.unwrap_or_default(),
                }
            };
            if !go {
                return;
            }
            let call = shared.run(&request);
            // Only now: at a stop the connections are cut once no call waits any more.
            drop(place);
            call
        }
    };
    let (mut reader, _) = stream.split();
    let answer = tokio::select! {
        biased;
        answer = &mut call => answer.unwrap_or_else(|_| call_refusal(call_failed::FAILED, None)),
        () = gone(&mut reader) => return,
    };
    send_and_close(stream, &answer, limit).await;
}

/// The server of the call socket. Its drop ends it as `close` does, without waiting.
pub struct CallServer {
    end: watch::Sender<bool>,
    running: Mutex<Option<JoinHandle<()>>>,
}

/// Listens on the socket, mode 0600; an old file there is removed first. It runs in the runtime that calls it.
pub fn start_call_server(options: CallServerOptions<'_>) -> Result<CallServer, String> {
    let listening = Private::listen(options.socket)?;
    let (end, ended) = watch::channel(false);
    let (stop_all, stop) = watch::channel(false);
    let (no_more, over) = watch::channel(false);
    let shared = Arc::new(Shared {
        handle: options.handle,
        request_timeout: options.request_timeout,
        go_margin: options.go_margin,
        waiting: watch::Sender::default(),
        stop,
        over,
    });
    let running = tokio::spawn(async move {
        let mut open = JoinSet::new();
        let mut ended = pin!(stopped(ended));
        loop {
            tokio::select! {
                biased;
                () = &mut ended => break,
                Some(_) = open.join_next() => {}
                stream = accepted(&listening) => {
                    if open.len() < MAX_CONNECTIONS {
                        open.spawn(serve(stream, shared.clone()));
                    }
                }
            }
        }
        shared.waiting.send_modify(|waiting| waiting.stopping = true);
        stop_all.send(true).ok();
        drop(listening);
        // A call that was acknowledged gets a short moment, so that a GO already sent runs it, with the stopped signal,
        // and its handler audits it. Then every connection goes.
        let mut waiting = shared.waiting.subscribe();
        let mut none_waits = pin!(waiting.wait_for(|waiting| waiting.count == 0));
        if tokio::time::timeout(STOP_GO_WAIT, &mut none_waits).await.is_err() {
            no_more.send(true).ok();
            none_waits.await.ok();
        }
        open.shutdown().await;
    });
    Ok(CallServer {
        end,
        running: Mutex::new(Some(running)),
    })
}

impl CallServer {
    /// Takes no new connection, tells the handlers to stop, closes every connection and removes the socket. It does not
    /// wait for the handlers, which go on to their end.
    pub async fn close(&self) {
        self.end.send(true).ok();
        let running = self.running.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(running) = running {
            running.await.ok();
        }
    }
}

impl Drop for CallServer {
    fn drop(&mut self) {
        self.end.send(true).ok();
    }
}

// Who has the call that `ask_call` asks for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Has {
    // The caller: the session runs nothing without GO.
    Caller,
    // The caller, while its GO is written.
    Going,
    // The session: GO was written in full, or it is one that runs a call without.
    Session,
}

fn read_answer(text: &str) -> Option<Answer> {
    let answer = js::parse(text).ok()?;
    let is_error = answer.get("isError")?.as_bool()?;
    Some(Answer {
        text: answer.get("text")?.as_str()?.to_owned(),
        is_error,
    })
}

/// Asks the session to carry out a call. It never fails: what went wrong is a refusal, and `not_sent` tells the caller
/// to audit it, as nobody runs that call. There is never a second try.
///
/// With `acks` the request carries `ackWaitMs`, and GO answers the acknowledgement while the caller still waits. A call
/// whose GO was written in full belongs to the session, which audits it, also when `leave` or the limit ends the wait
/// after it. Without `acks`, only a call whose connection never opened is `not_sent`.
pub async fn ask_call(socket: &str, request: &Value, wait: Duration, options: CallOptions<'_>) -> CallAnswer {
    let started = Instant::now();
    let target = options.word.zip(request.get("name").and_then(Value::as_str));
    let refusal = |why: &str| CallAnswer {
        answer: call_refusal(why, target),
        not_sent: None,
    };
    let unsent = |why: &str, short: &str| {
        let not_sent = Some(NotSent {
            reason: why.into(),
            short: short.into(),
        });
        CallAnswer {
            not_sent,
            ..refusal(why)
        }
    };
    let failed = |has: Has, why: &str| match has {
        Has::Session => refusal(why),
        Has::Caller | Has::Going => unsent(why, "session did not answer"),
    };

    if shared::too_deep(request, MAX_DEPTH) {
        return unsent(call_failed::UNSENDABLE, "call not sent");
    }
    let wait_ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
    let line = if options.acks {
        // What is no object is sent as one with this field alone, and refused by the session.
        let mut asking = request.as_object().cloned().unwrap_or_default();
        asking.insert("ackWaitMs".into(), wait_ms.into());
        js::stringify(&asking.into()) + "\n"
    } else {
        js::stringify(request) + "\n"
    };
    if line.len() > MAX_CALL_BYTES {
        return unsent(call_failed::UNSENDABLE, "call not sent");
    }
    // A session runs a call that asks with 0 at once, without a GO.
    if options.acks && wait_ms == 0 {
        return failed(Has::Caller, call_failed::TIMED_OUT);
    }

    let mut left = pin!(async {
        match options.leave {
            Some(leave) => stopped(leave).await,
            None => std::future::pending().await,
        }
    });
    let mut limit = pin!(tokio::time::sleep(wait));
    let mut stream = tokio::select! {
        biased;
        () = &mut left => return failed(Has::Caller, call_failed::NO_ANSWER),
        () = &mut limit => return failed(Has::Caller, call_failed::TIMED_OUT),
        stream = UnixStream::connect(socket) => match stream {
            Ok(stream) => stream,
            Err(_) => return failed(Has::Caller, call_failed::NO_ANSWER),
        },
    };
    let (mut reader, mut writer) = stream.split();
    let mut has = if options.acks { Has::Caller } else { Has::Session };
    // What is still to be written: the request, and then GO.
    let mut out = line.into_bytes();
    let mut written = 0;
    let mut buffer = vec![0; PIECE];
    let (mut decoder, mut text) = (Decoder::default(), String::new());
    let most = MAX_ANSWER_BYTES + if options.acks { ACK_LINE.len() } else { 0 };
    loop {
        let rest = out.get(written..).unwrap_or_default();
        tokio::select! {
            biased;
            () = &mut left => return failed(has, call_failed::NO_ANSWER),
            () = &mut limit => return failed(has, call_failed::TIMED_OUT),
            wrote = writer.write(rest), if !rest.is_empty() => {
                let Ok(count @ 1..) = wrote else {
                    return failed(has, call_failed::NO_ANSWER);
                };
                written += count;
                if has == Has::Going && written == out.len() {
                    has = Has::Session;
                }
            }
            read = reader.read(&mut buffer) => match read {
                Err(_) => return failed(has, call_failed::NO_ANSWER),
                Ok(0) => {
                    text += decoder.end();
                    break;
                }
                Ok(count) => {
                    text += &decoder.push(buffer.get(..count).unwrap_or_default());
                    if has == Has::Caller && text.starts_with(ACK_LINE) {
                        // An acknowledgement that a frozen caller reads too late gets no GO. The clock is asked, as the
                        // timer may not have run yet.
                        if started.elapsed() >= wait {
                            return failed(has, call_failed::TIMED_OUT);
                        }
                        out.extend_from_slice(GO_LINE.as_bytes());
                        has = Has::Going;
                    } else if has == Has::Caller && !ACK_LINE.starts_with(&text) {
                        // An older session: it runs the call without a GO.
                        has = Has::Session;
                    }
                    if text.len() > most {
                        return refusal(call_failed::REPLY_TOO_LARGE);
                    }
                }
            },
        }
    }
    let answer = text.strip_prefix(ACK_LINE).unwrap_or(&text);
    if answer.is_empty() {
        return failed(has, call_failed::NO_ANSWER);
    }
    let read = read_answer(answer).map(|answer| CallAnswer { answer, not_sent: None });
    read.unwrap_or_else(|| failed(has, call_failed::BAD_REPLY))
}

/// The way to the running session over its sockets.
pub struct Link;

impl SessionLink for Link {
    fn call<'a>(
        &'a self,
        socket: &'a str,
        request: &'a Value,
        wait: Duration,
        options: CallOptions<'a>,
    ) -> Boxed<'a, CallAnswer> {
        Box::pin(ask_call(socket, request, wait, options))
    }

    fn review<'a>(
        &'a self,
        socket: &'a str,
        subject: &'a Value,
        wait: Duration,
        leave: Option<Stop>,
    ) -> Boxed<'a, Reviewed> {
        Box::pin(ask_review(socket, subject, wait, leave))
    }
}
