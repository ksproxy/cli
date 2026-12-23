//! src/web/server.js: the web server of `ksproxy start --view`. It listens on 127.0.0.1 only, serves a fixed list of
//! files from memory, and gives four answers behind a key: a stream of the picture and its changes, older log lines,
//! one record, and the rule test. Requests are read as the server of Node reads them (`ksp_wire::http`). Nothing here
//! writes the key, the Authorization header or a body to a log, a file or an error text, and no cookie is read or set.

use std::collections::VecDeque;
use std::net::{SocketAddr, TcpListener};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ksp_base::js;
use ksp_base::time::now_ms;
use ksp_base::traits::Boxed;
use ksp_wire::http::{Expect, Head, Parser, Part};
use ksp_wire::token::{digest_of, same_digest};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::Notify;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;

use crate::page_files::PageFile;
use crate::state::{OnChange, State};
use crate::tester_route::{MAX_TEST_BODY, is_place};

/// What the server reads of the state of the page.
pub(crate) trait PageState: Send + Sync {
    fn open(&self, on_change: OnChange);
    fn close(&self);
    /// The lines of the whole state, encoded, without their ends.
    fn picture(&self) -> Vec<Arc<str>>;
    fn projects(&self) -> Vec<String>;
    fn older(&self, project: &str, at: &str) -> Option<Vec<Value>>;
    fn record(&self, project: &str, at: &str) -> Option<Value>;
}

impl PageState for State {
    fn open(&self, on_change: OnChange) {
        State::open(self, on_change);
    }

    fn close(&self) {
        State::close(self);
    }

    fn picture(&self) -> Vec<Arc<str>> {
        State::picture(self)
    }

    fn projects(&self) -> Vec<String> {
        State::projects(self)
    }

    fn older(&self, project: &str, at: &str) -> Option<Vec<Value>> {
        State::older(self, project, at)
    }

    fn record(&self, project: &str, at: &str) -> Option<Value> {
        State::record(self, project, at)
    }
}

/// Answers a rule test: the status and the value for a body.
pub(crate) type Ask = Arc<dyn Fn(&Value) -> Boxed<'static, (u16, Value)> + Send + Sync>;

/// The limits of the server.
#[derive(Clone, Copy)]
pub(crate) struct PageLimits {
    pub max_tabs: usize,
    pub stall: Duration,
    pub chunk: usize,
    pub idle: Duration,
    pub request: Duration,
}

impl Default for PageLimits {
    fn default() -> PageLimits {
        PageLimits {
            max_tabs: 4,
            stall: Duration::from_secs(30),
            chunk: 65536,
            // Node keeps a connection a second past the 5 s that it names.
            idle: Duration::from_secs(6),
            request: Duration::from_secs(10),
        }
    }
}

/// A page server that runs; its drop closes it and every tab.
pub(crate) struct Server {
    address: SocketAddr,
    #[cfg(test)]
    shared: Arc<Shared>,
    // It owns the tasks of the connections: its end is theirs.
    accept: JoinHandle<()>,
}

impl Server {
    pub fn port(&self) -> u16 {
        self.address.port()
    }

    #[cfg(test)]
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// The number of open stream tabs.
    #[cfg(test)]
    pub fn tabs(&self) -> usize {
        self.shared.tabs().len()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.accept.abort();
    }
}

// The most bytes of the address and the headers of a request, and the most headers: maxHeaderSize and maxHeadersCount.
const HEAD_BYTES: usize = 8192;
const HEADERS: usize = 50;
// A tab whose waiting changes pass this many bytes is cut.
const MAX_QUEUE: usize = 8 * 1024 * 1024;
// How long the last bytes of a client are read after the answer that closes: without that the answer can be lost.
const LINGER: Duration = Duration::from_secs(1);
const TEST_PATH: &str = "/api/test";
const JSON_TYPE: &str = "application/json; charset=utf-8";
const SAFE_HEADERS: &str = "Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; require-trusted-types-for 'script'; trusted-types 'none'\r\n\
    X-Content-Type-Options: nosniff\r\n\
    Referrer-Policy: no-referrer\r\n\
    Cache-Control: no-store\r\n\
    Cross-Origin-Resource-Policy: same-origin\r\n";
const KEEP: &str = "Connection: keep-alive\r\nKeep-Alive: timeout=5\r\n";
const CLOSE: &str = "Connection: close\r\n";

// What all connections share.
struct Shared {
    port: u16,
    key: [u8; 32],
    files: &'static [PageFile],
    state: Arc<dyn PageState>,
    ask: Option<Ask>,
    limits: PageLimits,
    tabs: Mutex<Vec<Arc<Tab>>>,
    // Held around each decision to open or to close the state, never by a change.
    life: Mutex<()>,
}

// What a mutex holds, also after a panic with it: no call leaves it half changed.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn tabs(&self) -> MutexGuard<'_, Vec<Arc<Tab>>> {
        lock(&self.tabs)
    }

    // The tab leaves the list and its connection ends.
    fn cut(&self, tab: &Arc<Tab>) {
        self.tabs().retain(|other| !Arc::ptr_eq(other, tab));
        tab.cut.notify_one();
    }

    // One change of the state, as one JSON line, for every tab.
    fn change(&self, line: &Arc<str>) {
        let tabs = self.tabs().clone();
        for tab in tabs {
            let over = {
                let mut waiting = lock(&tab.waiting);
                waiting.bytes += line.len() + 1;
                waiting.lines.push_back(Arc::clone(line));
                // A tab that takes the change now is not cut, only one whose queue stays over the limit.
                waiting.held && waiting.bytes > MAX_QUEUE
            };
            tab.more.notify_one();
            if over {
                self.cut(&tab);
            }
        }
    }
}

// The changes that wait for a tab.
struct Waiting {
    // The lines, each shared with every other tab, and their bytes with their ends.
    lines: VecDeque<Arc<str>>,
    bytes: usize,
    // Whether the tab cannot take them now: its picture is being made, or a piece is being written.
    held: bool,
}

struct Tab {
    waiting: Mutex<Waiting>,
    more: Notify,
    cut: Notify,
}

// A tab in the list: however its connection ends, it leaves the list, and the last one closes the state.
struct Listed {
    shared: Arc<Shared>,
    tab: Arc<Tab>,
}

impl Drop for Listed {
    fn drop(&mut self) {
        let _life = lock(&self.shared.life);
        let empty = {
            let mut tabs = self.shared.tabs();
            tabs.retain(|other| !Arc::ptr_eq(other, &self.tab));
            tabs.is_empty()
        };
        if empty {
            // The failure of the state is not the failure of the server.
            catch_unwind(AssertUnwindSafe(|| self.shared.state.close())).ok();
        }
    }
}

/// Starts the page server on a socket that listens already. It needs a runtime. A key that is not 64 hex characters is
/// refused, in an error that does not show it.
pub(crate) fn start_page(
    key: &str,
    files: &'static [PageFile],
    state: Arc<dyn PageState>,
    ask: Option<Ask>,
    limits: PageLimits,
    listener: TcpListener,
) -> Result<Server, &'static str> {
    if key.len() != 64 || !key.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) {
        return Err("the key must be 64 hex characters");
    }
    let listen = "the page cannot listen";
    listener.set_nonblocking(true).map_err(|_| listen)?;
    let listener = tokio::net::TcpListener::from_std(listener).map_err(|_| listen)?;
    let address = listener.local_addr().map_err(|_| listen)?;
    let shared = Arc::new(Shared {
        port: address.port(),
        key: digest_of(key),
        files,
        state,
        ask,
        limits,
        tabs: Mutex::default(),
        life: Mutex::default(),
    });
    #[cfg(test)]
    let kept = Arc::clone(&shared);
    let accept = tokio::spawn(accept(listener, shared));
    Ok(Server {
        address,
        #[cfg(test)]
        shared: kept,
        accept,
    })
}

async fn accept(listener: tokio::net::TcpListener, shared: Arc<Shared>) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            taken = listener.accept() => match taken {
                Ok((stream, _)) => {
                    let (input, output) = stream.into_split();
                    let connection = Connection::new(Arc::clone(&shared), input, output);
                    connections.spawn(connection.serve());
                }
                // Too many open files, say: not a reason to stop.
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            },
            Some(_) = connections.join_next() => {}
        }
    }
}

// An answer that is whole at once.
struct Reply {
    status: u16,
    kind: &'static str,
    // Headers after Content-Length.
    extra: &'static str,
    body: Vec<u8>,
    // The connection closes after it, whatever the request says: `extra` says it,
    last: bool,
    // or the header at its usual place does.
    close: bool,
}

impl Reply {
    fn new(status: u16, kind: &'static str, body: Vec<u8>) -> Reply {
        Reply {
            status,
            kind,
            extra: "",
            body,
            last: false,
            close: false,
        }
    }

    fn json(status: u16, value: &Value) -> Reply {
        Reply::new(status, JSON_TYPE, js::stringify(value).into_bytes())
    }

    fn error(status: u16, text: &str) -> Reply {
        Reply::json(status, &json!({ "error": text }))
    }

    fn not_found() -> Reply {
        Reply::error(404, "not found")
    }

    fn failed() -> Reply {
        Reply::error(500, "failed")
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        417 => "Expectation Failed",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    }
}

// The Date header: `Date.prototype.toUTCString`.
fn date() -> String {
    let now = jiff::Timestamp::from_millisecond(now_ms()).unwrap_or_default();
    format!("Date: {}\r\n", now.strftime("%a, %d %b %Y %H:%M:%S GMT"))
}

// The names and values of a query, as `URLSearchParams` reads them.
fn params(query: &str) -> Vec<(String, String)> {
    let decode = |text: &str| {
        let mut bytes = Vec::with_capacity(text.len());
        let mut rest = text.as_bytes();
        while let Some((&byte, after)) = rest.split_first() {
            let hex = |digit: &u8| char::from(*digit).to_digit(16);
            let pair = after.first().and_then(hex).zip(after.get(1).and_then(hex));
            match (byte, pair) {
                (b'%', Some((high, low))) => {
                    bytes.push(u8::try_from(high * 16 + low).unwrap_or_default());
                    rest = after.get(2..).unwrap_or_default();
                    continue;
                }
                (b'+', _) => bytes.push(b' '),
                _ => bytes.push(byte),
            }
            rest = after;
        }
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let pairs = query.split('&').filter(|pair| !pair.is_empty());
    pairs
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(name), decode(value))
        })
        .collect()
}

// The value of a parameter that is there exactly once.
fn one<'a>(params: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let mut all = params.iter().filter(|(known, _)| known == name);
    let first = all.next()?;
    all.next().is_none().then_some(first.1.as_str())
}

// What a request gets.
enum Answer {
    Reply(Reply),
    // The rule test: its body comes first.
    Test(Ask),
    Stream,
}

impl Shared {
    fn answer(&self, head: &Head) -> Answer {
        let refused = |text| Answer::Reply(Reply::error(403, text));
        // Host and Origin first, on every route: this stops a page of another site, also by a rebound name.
        let here = |text: &str, before: &str| {
            let at = text.strip_prefix(before);
            at.and_then(|at| at.strip_prefix("127.0.0.1:").or_else(|| at.strip_prefix("localhost:")))
                .is_some_and(|port| port == self.port.to_string())
        };
        if !head.host.as_deref().is_some_and(|host| here(host, ""))
            || head.origin.as_deref().is_some_and(|origin| !here(origin, "http://"))
        {
            return refused("not allowed");
        }
        let (path, query) = head.url.split_once('?').unwrap_or((&head.url, ""));
        // HEAD is not served either. The rule test is POST only, and its Origin must be there.
        let testing = path == TEST_PATH;
        let method = if testing { "POST" } else { "GET" };
        if head.method != method {
            let mut reply = Reply::error(405, &format!("{method} only"));
            reply.extra = if testing { "Allow: POST\r\n" } else { "Allow: GET\r\n" };
            return Answer::Reply(reply);
        }
        if testing && head.origin.is_none() {
            return refused("not allowed");
        }
        if matches!(path, TEST_PATH | "/api/stream" | "/api/log" | "/api/record") {
            let header = head.authorization.as_deref().unwrap_or_default();
            let presented = header.strip_prefix("Bearer ").unwrap_or_default();
            if !same_digest(&digest_of(presented), &self.key) {
                return Answer::Reply(Reply::error(401, "key needed"));
            }
            return self.api(path, query, head);
        }
        let name = if path == "/" {
            "index.html"
        } else {
            path.get(1..).unwrap_or_default()
        };
        Answer::Reply(match self.files.iter().find(|file| file.name == name) {
            Some(file) => Reply::new(200, file.kind, file.body.to_vec()),
            None => Reply::not_found(),
        })
    }

    fn api(&self, path: &str, query: &str, head: &Head) -> Answer {
        match path {
            "/api/stream" => Answer::Stream,
            TEST_PATH => {
                let Some(ask) = &self.ask else {
                    return Answer::Reply(Reply::not_found());
                };
                let kind = head.content_type.as_deref().unwrap_or_default();
                let kind = js::lower(js::trim(kind.split(';').next().unwrap_or_default()));
                if kind != "application/json" {
                    return Answer::Reply(test_failed(415, "bad_request"));
                }
                Answer::Test(Arc::clone(ask))
            }
            _ => {
                let found = catch_unwind(AssertUnwindSafe(|| self.one_of(path, &params(query))));
                Answer::Reply(match found {
                    Ok(Some(value)) => Reply::json(200, &value),
                    Ok(None) => Reply::not_found(),
                    Err(_) => Reply::failed(),
                })
            }
        }
    }

    // /api/log and /api/record: a project of the state and a place.
    fn one_of(&self, path: &str, params: &[(String, String)]) -> Option<Value> {
        let (project, at) = (one(params, "project")?, one(params, "at")?);
        if !is_place(at) || !self.state.projects().iter().any(|known| known == project) {
            return None;
        }
        if path == "/api/log" {
            self.state.older(project, at).map(|lines| json!({ "lines": lines }))
        } else {
            self.state.record(project, at)
        }
    }
}

// A failed rule test, as src/web/tester-route.js answers one.
fn test_failed(status: u16, code: &str) -> Reply {
    let error = if code == "too_large" {
        "the test is too large"
    } else {
        "the test is not valid"
    };
    Reply::json(status, &json!({"ok": false, "code": code, "error": error}))
}

// Why no further request comes of a connection.
enum Stop {
    // The other side is done, or the answer was the last one.
    End,
    // The request is broken, or did not end in time: it gets a 400 when nothing was written yet.
    Refused,
}

// One connection, with the bytes that came and are not read yet.
struct Connection {
    shared: Arc<Shared>,
    input: OwnedReadHalf,
    output: OwnedWriteHalf,
    parser: Parser,
    pending: Vec<u8>,
    // The first line of the request that is being read: its version is there.
    line: Vec<u8>,
    wrote: bool,
}

impl Connection {
    fn new(shared: Arc<Shared>, input: OwnedReadHalf, output: OwnedWriteHalf) -> Connection {
        let parser = Parser::with_limits(HEAD_BYTES, HEADERS);
        Connection {
            shared,
            input,
            output,
            parser,
            pending: Vec::new(),
            line: Vec::new(),
            wrote: false,
        }
    }

    async fn serve(mut self) {
        let Stop::Refused = self.requests().await else {
            return self.close().await;
        };
        if !self.wrote {
            let text = format!("HTTP/1.1 400 Bad Request\r\n{SAFE_HEADERS}Content-Length: 0\r\n{CLOSE}\r\n");
            self.write(text.as_bytes()).await.ok();
            self.close().await;
        }
    }

    // Says that no more comes, and reads on for a moment what still does.
    async fn close(mut self) {
        self.output.shutdown().await.ok();
        let mut buffer = [0; 4096];
        let rest = async { while let Ok(1..) = self.input.read(&mut buffer).await {} };
        tokio::time::timeout(LINGER, rest).await.ok();
    }

    async fn write(&mut self, bytes: &[u8]) -> Result<(), Stop> {
        self.wrote = true;
        let stall = self.shared.limits.stall;
        match tokio::time::timeout(stall, self.output.write_all(bytes)).await {
            Ok(Ok(())) => Ok(()),
            _ => Err(Stop::End),
        }
    }

    // The next part of the request, read by `by`.
    async fn part(&mut self, by: Instant) -> Result<Part, Stop> {
        loop {
            let (used, part) = self.parser.next(&self.pending).map_err(|_| Stop::Refused)?;
            if !matches!(part, Some(Part::Data(_))) {
                for byte in self.pending.iter().take(used) {
                    let done = self.line.ends_with(b"\r");
                    if !done && (!self.line.is_empty() || !matches!(byte, b'\r' | b'\n')) {
                        self.line.push(*byte);
                    }
                }
            }
            if let Some(part) = part {
                if let Part::Data(took) = part {
                    // The bytes of the body are the last of those that were used.
                    self.pending.drain(..used - took);
                } else {
                    self.pending.drain(..used);
                }
                return Ok(part);
            }
            self.pending.drain(..used);
            let mut buffer = [0; 4096];
            let read = tokio::time::timeout_at(by, self.input.read(&mut buffer)).await;
            match read {
                Ok(Ok(read @ 1..)) => self.pending.extend_from_slice(buffer.get(..read).unwrap_or_default()),
                // The other side is done, or says nothing more: in the middle of a request that is an error.
                Ok(_) | Err(_) if !self.parser.at_rest() => return Err(Stop::Refused),
                // And so is a connection that never said anything.
                Err(_) if !self.wrote => return Err(Stop::Refused),
                _ => return Err(Stop::End),
            }
        }
    }

    // The head of the next request. A connection that rests is closed after a while.
    async fn head(&mut self, after_answer: bool) -> Result<Box<Head>, Stop> {
        let limits = self.shared.limits;
        if after_answer && self.pending.is_empty() {
            let mut buffer = [0; 4096];
            match tokio::time::timeout(limits.idle, self.input.read(&mut buffer)).await {
                Ok(Ok(read @ 1..)) => self.pending.extend_from_slice(buffer.get(..read).unwrap_or_default()),
                _ => return Err(Stop::End),
            }
        }
        self.line.clear();
        match self.part(Instant::now() + limits.request).await? {
            Part::Head(head) => Ok(head),
            _ => Err(Stop::Refused),
        }
    }

    // The body of a request that nobody reads.
    async fn pass_body(&mut self) -> Result<(), Stop> {
        let by = Instant::now() + self.shared.limits.request;
        loop {
            match self.part(by).await? {
                Part::Data(took) => {
                    self.pending.drain(..took);
                }
                Part::End => return Ok(()),
                Part::Head(_) => return Err(Stop::Refused),
            }
        }
    }

    async fn send(&mut self, reply: Reply, head: &Head) -> Result<(), Stop> {
        let keep = head.keep_alive && !reply.last && !reply.close;
        let connection = match (reply.last, keep) {
            (true, _) => "",
            (false, true) => KEEP,
            (false, false) => CLOSE,
        };
        let mut bytes = format!(
            "HTTP/1.1 {} {}\r\n{SAFE_HEADERS}Content-Type: {}\r\nContent-Length: {}\r\n{}{}{connection}\r\n",
            reply.status,
            reason(reply.status),
            reply.kind,
            reply.body.len(),
            reply.extra,
            date(),
        )
        .into_bytes();
        if head.method != "HEAD" {
            bytes.extend(reply.body);
        }
        self.write(&bytes).await?;
        if keep { Ok(()) } else { Err(Stop::End) }
    }

    // Answers one request after the other until none can come.
    async fn requests(&mut self) -> Stop {
        let mut after_answer = false;
        loop {
            if let Err(stop) = self.request(after_answer).await {
                return stop;
            }
            after_answer = true;
        }
    }

    async fn request(&mut self, after_answer: bool) -> Result<(), Stop> {
        let head = self.head(after_answer).await?;
        let line = self.line.strip_suffix(b"\r").unwrap_or(&self.line);
        let newest = line.ends_with(b" HTTP/1.1");
        // Node refuses this before anything else, without the headers of the page.
        if newest && head.host.is_none() {
            // The end of its chunks, but none after HEAD.
            let end = if head.method == "HEAD" { "" } else { "0\r\n\r\n" };
            let text = format!(
                "HTTP/1.1 400 Bad Request\r\n{CLOSE}{}Transfer-Encoding: chunked\r\n\r\n{end}",
                date()
            );
            self.write(text.as_bytes()).await?;
            return Err(Stop::End);
        }
        if head.method == "CONNECT" {
            return Err(Stop::End);
        }
        // Any Expect header is refused, 100-continue too: its body will not come.
        let expect = head.expect();
        let answer = if expect == Expect::Nothing {
            self.shared.answer(&head)
        } else {
            let mut reply = Reply::error(417, "not supported");
            reply.close = expect == Expect::Continue;
            Answer::Reply(reply)
        };
        match answer {
            Answer::Reply(reply) => {
                // The body that a 100-continue waits to send never comes.
                let last = reply.last || reply.close;
                self.send(reply, &head).await?;
                if last {
                    return Err(Stop::End);
                }
                self.pass_body().await
            }
            Answer::Test(ask) => self.test(&head, ask).await,
            Answer::Stream => self.stream(&head, newest).await,
        }
    }

    // The body of the rule test: at most MAX_TEST_BODY bytes (a larger one is answered at once, and the connection
    // closed), JSON; then ask's answer. A request that ends before its body is whole gets nothing of ask.
    async fn test(&mut self, head: &Head, ask: Ask) -> Result<(), Stop> {
        let by = Instant::now() + self.shared.limits.request;
        let mut body = Vec::new();
        loop {
            match self.part(by).await? {
                Part::Data(took) => {
                    body.extend(self.pending.drain(..took));
                    if body.len() > MAX_TEST_BODY {
                        let mut reply = test_failed(413, "too_large");
                        reply.extra = CLOSE;
                        reply.last = true;
                        return self.send(reply, head).await;
                    }
                }
                Part::End => break,
                Part::Head(_) => return Err(Stop::Refused),
            }
        }
        let reply = match js::parse(&String::from_utf8_lossy(&body)) {
            Err(_) => test_failed(400, "bad_request"),
            // In a task of its own, so that a fault of it is an answer too.
            Ok(body) => match tokio::spawn(async move { ask(&body).await }).await {
                Ok((status, value)) => Reply::json(status, &value),
                Err(_) => Reply::failed(),
            },
        };
        self.send(reply, head).await
    }

    // A stream tab: the picture, then each change, until either side ends it.
    async fn stream(&mut self, head: &Head, chunked: bool) -> Result<(), Stop> {
        let (listed, items) = match self.open_tab() {
            Ok(open) => open,
            Err(Some(reply)) => {
                self.send(reply, head).await?;
                return self.pass_body().await;
            }
            // The tab was cut while it opened: nothing more to do for it.
            Err(None) => return Err(Stop::End),
        };
        let connection = if head.keep_alive { KEEP } else { CLOSE };
        let chunks = if chunked { "Transfer-Encoding: chunked\r\n" } else { "" };
        let text = format!(
            "HTTP/1.1 200 OK\r\n{SAFE_HEADERS}Content-Type: application/x-ndjson; charset=utf-8\r\n{}{connection}{chunks}\r\n",
            date(),
        );
        self.write(text.as_bytes()).await?;
        let Connection {
            input,
            output,
            parser,
            pending,
            ..
        } = self;
        let tab = Arc::clone(&listed.tab);
        let limits = listed.shared.limits;
        tokio::select! {
            () = tab.cut.notified() => {}
            () = feed(output, &tab, items, limits, chunked) => {}
            () = drain(input, parser, pending) => {}
        }
        Err(Stop::End)
    }

    // A new tab with the picture for it. An error is the refusal, or nothing for a tab that is gone already.
    fn open_tab(&self) -> Result<(Listed, Vec<Arc<str>>), Option<Reply>> {
        let shared = &self.shared;
        let tab = Arc::new(Tab {
            waiting: Mutex::new(Waiting {
                lines: VecDeque::new(),
                bytes: 0,
                held: true,
            }),
            more: Notify::new(),
            cut: Notify::new(),
        });
        let first = {
            let _life = lock(&shared.life);
            let mut tabs = shared.tabs();
            if tabs.len() >= shared.limits.max_tabs {
                return Err(Some(Reply::error(429, "too many tabs")));
            }
            tabs.push(Arc::clone(&tab));
            tabs.len() == 1
        };
        let listed = Listed {
            shared: Arc::clone(shared),
            tab,
        };
        let items = catch_unwind(AssertUnwindSafe(|| {
            if first {
                let changes = Arc::downgrade(shared);
                shared.state.open(Box::new(move |line| {
                    if let Some(shared) = changes.upgrade() {
                        shared.change(line);
                    }
                }));
            }
            shared.state.picture()
        }))
        .map_err(|_| Some(Reply::failed()))?;
        if !shared.tabs().iter().any(|other| Arc::ptr_eq(other, &listed.tab)) {
            return Err(None);
        }
        Ok((listed, items))
    }
}

// Writes the picture in pieces and then the changes, until the tab takes nothing for the stall time.
async fn feed(output: &mut OwnedWriteHalf, tab: &Tab, items: Vec<Arc<str>>, limits: PageLimits, chunked: bool) {
    // What is being written, first the picture: taken from the queue, it counts no more, as in Node.
    let mut sending: VecDeque<Arc<str>> = items.into();
    loop {
        {
            let mut waiting = lock(&tab.waiting);
            if sending.is_empty() {
                sending = std::mem::take(&mut waiting.lines);
                waiting.bytes = 0;
            }
            waiting.held = !sending.is_empty();
        }
        // A piece at a time is copied out of the shared lines.
        let mut piece = String::new();
        while piece.len() < limits.chunk {
            let Some(line) = sending.pop_front() else {
                break;
            };
            piece += &line;
            piece.push('\n');
        }
        if piece.is_empty() {
            tab.more.notified().await;
            continue;
        }
        if chunked {
            piece = format!("{:x}\r\n{piece}\r\n", piece.len());
        }
        let write = tokio::time::timeout(limits.stall, output.write_all(piece.as_bytes())).await;
        if !matches!(write, Ok(Ok(()))) {
            return;
        }
    }
}

// What a client sends while its stream is open: it ends the tab when it ends or is no request. A request is not served.
async fn drain(input: &mut OwnedReadHalf, parser: &mut Parser, pending: &mut Vec<u8>) {
    let mut buffer = [0; 4096];
    loop {
        while !pending.is_empty() {
            let Ok((used, _)) = parser.next(pending) else {
                return;
            };
            pending.drain(..used);
        }
        match input.read(&mut buffer).await {
            Ok(read @ 1..) => pending.extend_from_slice(buffer.get(..read).unwrap_or_default()),
            _ => return,
        }
    }
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
