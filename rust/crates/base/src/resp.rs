//! src/kinds/engines/resp.js: the Redis protocol spoken directly over TCP or TLS. It writes one command as an array of
//! bulk strings, reads the server's reply with a strict incremental reader, and prints the reply as the usual client
//! does. The bytes the server sends and the words the agent chose are both treated as hostile.

use crate::http::tcp::connect_tcp;
use crate::http::tls;
use crate::traits::Duplex;
use std::fmt;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;

pub const MAX_DEPTH: usize = 32;
const HEADER_LIMIT: usize = 21;

const REACH_FAILED: &str = "the server could not be reached\n";
const TLS_FAILED: &str = "the server could not be reached over TLS, or its certificate is not trusted for this host\n";
const CONNECTION_FAILED: &str = "the connection to the server failed\n";
const CLOSED_EARLY: &str = "the server closed the connection before it answered\n";
const AUTH_FAILED: &str = "the server did not accept the credentials\n";
const OVER_LIMIT: &str = "the reply is larger than the output limit";

/// A reply the reader refuses. `overflow` is true when the reply passed the size limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyError {
    pub message: String,
    pub overflow: bool,
}

fn refused(message: impl Into<String>) -> ReplyError {
    ReplyError {
        message: message.into(),
        overflow: false,
    }
}

fn over_limit() -> ReplyError {
    ReplyError {
        message: OVER_LIMIT.into(),
        overflow: true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aggregate {
    Array,
    Map,
    Set,
    Push,
}

impl Aggregate {
    pub fn name(self) -> &'static str {
        match self {
            Aggregate::Array => "array",
            Aggregate::Map => "map",
            Aggregate::Set => "set",
            Aggregate::Push => "push",
        }
    }

    fn empty_text(self) -> &'static str {
        match self {
            Aggregate::Array | Aggregate::Push => "(empty array)",
            Aggregate::Set => "(empty set)",
            Aggregate::Map => "(empty hash)",
        }
    }
}

/// One reply. A map holds its keys and values one after the other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Simple(Vec<u8>),
    Error(Vec<u8>),
    Bulk(Vec<u8>),
    Verbatim { format: String, data: Vec<u8> },
    Integer(String),
    Double(String),
    Big(String),
    Boolean(bool),
    Null,
    Aggregate(Aggregate, Vec<Reply>),
}

/// One command as an array of bulk strings: *N, then $len (in bytes) and the word for each word. Because every word is
/// length-prefixed, no word can end the command or start another one. The inline form is never written.
pub fn encode_command<S: AsRef<str>>(words: &[S]) -> Result<Vec<u8>, &'static str> {
    if words.is_empty() {
        return Err("a command is a non-empty list of strings");
    }
    let mut out = format!("*{}\r\n", words.len()).into_bytes();
    for word in words {
        let data = word.as_ref().as_bytes();
        out.extend_from_slice(format!("${}\r\n", data.len()).as_bytes());
        out.extend_from_slice(data);
        out.extend_from_slice(b"\r\n");
    }
    Ok(out)
}

fn all_digits(text: &[u8]) -> bool {
    !text.is_empty() && text.iter().all(u8::is_ascii_digit)
}

fn unsigned(text: &[u8]) -> &[u8] {
    match text {
        [b'-' | b'+', rest @ ..] => rest,
        _ => text,
    }
}

fn is_double(text: &[u8]) -> bool {
    let text = unsigned(text);
    if text == b"inf" || text == b"nan" {
        return true;
    }
    let (number, exponent) = match text.iter().position(|&c| c == b'e' || c == b'E') {
        Some(at) => (&text[..at], Some(&text[at + 1..])),
        None => (text, None),
    };
    let mut parts = number.splitn(2, |&c| c == b'.');
    let whole = parts.next().is_some_and(all_digits);
    whole && parts.next().is_none_or(all_digits) && exponent.is_none_or(|e| all_digits(unsigned(e)))
}

/// The number in a length header; `None` for the -1 that is allowed where a null is. Checked before anything is
/// allocated from it.
fn read_length(text: &[u8], nullable: bool) -> Result<Option<u64>, ReplyError> {
    if text == b"-1" && nullable {
        return Ok(None);
    }
    if text.strip_prefix(b"-").is_some_and(all_digits) {
        return Err(refused("a length is negative"));
    }
    let plain = text == b"0" || (all_digits(text) && text.len() <= 18 && text[0] != b'0');
    std::str::from_utf8(text)
        .ok()
        .filter(|_| plain)
        .and_then(|t| t.parse().ok())
        .map(Some)
        .ok_or_else(|| refused("a length is not a number"))
}

fn line_value(kind: u8, line: &[u8]) -> Result<Reply, ReplyError> {
    let text = || String::from_utf8_lossy(line).into_owned();
    match kind {
        b'+' | b'-' => {
            if line.contains(&b'\n') || line.contains(&b'\r') {
                return Err(refused("a simple string or an error holds a line break"));
            }
            Ok(if kind == b'+' {
                Reply::Simple(line.to_vec())
            } else {
                Reply::Error(line.to_vec())
            })
        }
        b':' => {
            let digits = unsigned(line);
            if !all_digits(digits) || digits.len() > 20 {
                return Err(refused("an integer is not a number"));
            }
            Ok(Reply::Integer(text()))
        }
        b',' => {
            if !is_double(line) {
                return Err(refused("a double is not a number"));
            }
            Ok(Reply::Double(text()))
        }
        b'#' => match line {
            b"t" => Ok(Reply::Boolean(true)),
            b"f" => Ok(Reply::Boolean(false)),
            _ => Err(refused("a boolean is not t or f")),
        },
        b'(' => {
            if !all_digits(unsigned(line)) {
                return Err(refused("a big number is not a number"));
            }
            Ok(Reply::Big(text()))
        }
        _ => {
            if !line.is_empty() {
                return Err(refused("a null holds data"));
            }
            Ok(Reply::Null)
        }
    }
}

enum Element {
    Incomplete,
    /// An aggregate with items to come.
    Opened,
    Value(Reply),
}

struct Open {
    kind: Aggregate,
    remaining: u64,
    items: Vec<Reply>,
}

/// The strict incremental reader. `push` adds bytes as they arrive; `read` returns the next complete reply. It keeps
/// the aggregates it is inside on a stack, so no byte is read twice, and it counts every byte against `max_bytes`.
/// Nothing is allocated from a length the server sent before that length is checked.
pub struct ReplyReader {
    max_bytes: usize,
    max_depth: usize,
    data: Vec<u8>,
    start: usize,
    /// The bytes that were dropped from the front of `data`.
    base: usize,
    scan_from: usize,
    stack: Vec<Open>,
}

impl ReplyReader {
    pub fn new(max_bytes: usize, max_depth: usize) -> Self {
        ReplyReader {
            max_bytes,
            max_depth,
            data: Vec::new(),
            start: 0,
            base: 0,
            scan_from: 0,
            stack: Vec::new(),
        }
    }

    pub fn push(&mut self, chunk: &[u8]) -> Result<(), ReplyError> {
        if !self.fits(self.data.len().saturating_add(chunk.len()) as u64) {
            return Err(over_limit());
        }
        if self.start > self.data.len() / 2 {
            self.data.drain(..self.start);
            self.base += self.start;
            self.scan_from = self.scan_from.saturating_sub(self.start);
            self.start = 0;
        }
        self.data.extend_from_slice(chunk);
        Ok(())
    }

    /// Whether an element that ends at `offset` (in this buffer) could fit in the size limit.
    fn fits(&self, offset: u64) -> bool {
        (self.base as u64).saturating_add(offset) <= self.max_bytes as u64
    }

    fn element(&mut self) -> Result<Element, ReplyError> {
        let Some(&kind) = self.data.get(self.start) else {
            return Ok(Element::Incomplete);
        };
        let header = matches!(kind, b'$' | b'!' | b'=' | b'*' | b'%' | b'~' | b'>');
        if !header && !matches!(kind, b'+' | b'-' | b':' | b',' | b'#' | b'(' | b'_') {
            return Err(refused(format!("the reply has an unknown type byte 0x{kind:02x}")));
        }
        let from = (self.start + 1).max(self.scan_from);
        let found = self
            .data
            .get(from..)
            .and_then(|rest| rest.windows(2).position(|w| w == b"\r\n"));
        let Some(line_end) = found.map(|at| from + at) else {
            if header && self.data.len() - self.start > HEADER_LIMIT {
                return Err(refused("a length is not a number"));
            }
            self.scan_from = self.start.max(self.data.len() - 1);
            return Ok(Element::Incomplete);
        };
        let body = line_end + 2;
        let line = &self.data[self.start + 1..line_end];
        match kind {
            b'$' | b'!' | b'=' => {
                let size = read_length(line, kind == b'$')?;
                self.blob(kind, size, body)
            }
            b'*' | b'%' | b'~' | b'>' => {
                let count = read_length(line, kind == b'*')?;
                self.aggregate(kind, count, body)
            }
            _ => {
                let value = line_value(kind, line)?;
                self.start = body;
                Ok(Element::Value(value))
            }
        }
    }

    fn blob(&mut self, kind: u8, size: Option<u64>, body: usize) -> Result<Element, ReplyError> {
        let Some(size) = size else {
            self.start = body;
            return Ok(Element::Value(Reply::Null));
        };
        let after = (body as u64).saturating_add(size).saturating_add(2);
        if !self.fits(after) {
            return Err(over_limit());
        }
        if (self.data.len() as u64) < after {
            self.scan_from = self.start;
            return Ok(Element::Incomplete);
        }
        // Both fit in what is in the buffer.
        let (size, after) = (size as usize, after as usize);
        if &self.data[body + size..after] != b"\r\n" {
            return Err(refused("a bulk string does not end in CRLF"));
        }
        let data = self.data[body..body + size].to_vec();
        self.start = after;
        Ok(Element::Value(match kind {
            b'$' => Reply::Bulk(data),
            b'!' => Reply::Error(data),
            _ => {
                if data.get(3) != Some(&b':') {
                    return Err(refused("a verbatim string has no format"));
                }
                Reply::Verbatim {
                    format: data[..3].iter().map(|&b| char::from(b)).collect(),
                    data: data[4..].to_vec(),
                }
            }
        }))
    }

    fn aggregate(&mut self, byte: u8, count: Option<u64>, body: usize) -> Result<Element, ReplyError> {
        self.start = body;
        let Some(count) = count else {
            return Ok(Element::Value(Reply::Null));
        };
        let kind = match byte {
            b'*' => Aggregate::Array,
            b'%' => Aggregate::Map,
            b'~' => Aggregate::Set,
            _ => Aggregate::Push,
        };
        let elements = if kind == Aggregate::Map {
            count.saturating_mul(2)
        } else {
            count
        };
        // The shortest element is three bytes.
        if !self.fits((body as u64).saturating_add(elements.saturating_mul(3))) {
            return Err(over_limit());
        }
        if elements == 0 {
            return Ok(Element::Value(Reply::Aggregate(kind, Vec::new())));
        }
        if self.stack.len() >= self.max_depth {
            return Err(refused(format!(
                "the reply is nested deeper than {} levels",
                self.max_depth
            )));
        }
        self.stack.push(Open {
            kind,
            remaining: elements,
            items: Vec::new(),
        });
        Ok(Element::Opened)
    }

    pub fn read(&mut self) -> Result<Option<Reply>, ReplyError> {
        loop {
            let mut value = match self.element()? {
                Element::Incomplete => return Ok(None),
                Element::Opened => continue,
                Element::Value(value) => value,
            };
            loop {
                let Some(top) = self.stack.last_mut() else {
                    return Ok(Some(value));
                };
                top.items.push(value);
                top.remaining -= 1;
                if top.remaining > 0 {
                    break;
                }
                let (kind, items) = (top.kind, std::mem::take(&mut top.items));
                self.stack.pop();
                value = Reply::Aggregate(kind, items);
            }
        }
    }

    /// The bytes after the replies read so far.
    pub fn rest(&self) -> &[u8] {
        self.data.get(self.start..).unwrap_or_default()
    }
}

/// The first reply in `buffer` and the bytes after it, or `None` when the reply is not complete.
pub fn read_reply(buffer: &[u8], max_bytes: usize, max_depth: usize) -> Result<Option<(Reply, Vec<u8>)>, ReplyError> {
    let mut reader = ReplyReader::new(max_bytes, max_depth);
    reader.push(buffer)?;
    Ok(reader.read()?.map(|value| (value, reader.rest().to_vec())))
}

/// Bytes as text that cannot forge a line or hide a character: printable ASCII as it is, \\ \" \n \r \t \a \b, and
/// every other byte as \xHH.
fn escape_bytes(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len());
    for &byte in data {
        match byte {
            b'\\' => out.push_str("\\\\"),
            b'"' => out.push_str("\\\""),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x07 => out.push_str("\\a"),
            0x08 => out.push_str("\\b"),
            0x20..=0x7e => out.push(char::from(byte)),
            _ => out.push_str(&format!("\\x{byte:02x}")),
        }
    }
    out
}

/// A text as `format_reply` would print it inside a string, so that a secret can be found in the reply.
pub fn escape_text(text: &str) -> String {
    escape_bytes(text.as_bytes())
}

fn scalar_text(value: &Reply) -> String {
    match value {
        Reply::Simple(data) => escape_bytes(data),
        Reply::Error(data) => format!("(error) {}", escape_bytes(data)),
        Reply::Integer(text) => format!("(integer) {text}"),
        Reply::Double(text) => format!("(double) {text}"),
        Reply::Big(text) => format!("(big number) {text}"),
        Reply::Boolean(true) => "(true)".into(),
        Reply::Boolean(false) => "(false)".into(),
        Reply::Null => "(nil)".into(),
        Reply::Bulk(data) | Reply::Verbatim { data, .. } => format!("\"{}\"", escape_bytes(data)),
        // Aggregates are written line by line in `emit_lines`.
        Reply::Aggregate(kind, _) => kind.empty_text().into(),
    }
}

/// Where the lines of a reply go: they are kept until their bytes, each with its newline, pass `max_bytes`, and the
/// formatting stops there, so that a deep and wide reply is never built in full. Every line is ASCII.
struct Sink {
    lines: Vec<String>,
    bytes: usize,
    max_bytes: usize,
}

impl Sink {
    fn new(max_bytes: usize) -> Self {
        Sink {
            lines: Vec::new(),
            bytes: 0,
            max_bytes,
        }
    }

    fn add(&mut self, line: String) {
        self.bytes += line.len() + 1;
        self.lines.push(line);
    }

    fn full(&self) -> bool {
        self.bytes > self.max_bytes
    }

    fn left(&self) -> usize {
        self.max_bytes.saturating_sub(self.bytes)
    }
}

/// The lines of a value: a scalar on one line, an aggregate numbered with its items indented under their number.
/// `first` goes before the first line and `rest` before every other line, so each line is written once with its indent.
fn emit_lines(value: &Reply, first: &str, rest: &str, sink: &mut Sink) {
    let (kind, items) = match value {
        Reply::Aggregate(kind, items) if !items.is_empty() => (*kind, items),
        _ => return sink.add(format!("{first}{}", scalar_text(value))),
    };
    let map = kind == Aggregate::Map;
    let per_entry = if map { 2 } else { 1 };
    let count = items.len() / per_entry;
    let width = count.to_string().len();
    for (i, entry) in items.chunks_exact(per_entry).enumerate() {
        if sink.full() {
            break;
        }
        let number = format!("{:>width$}{} ", i + 1, if map { '#' } else { ')' });
        let head = format!("{}{number}", if i == 0 { first } else { rest });
        let pad = format!("{rest}{}", " ".repeat(number.len()));
        match entry {
            [key, item] => emit_entry(key, item, &head, &pad, sink),
            [item] => emit_lines(item, &head, &pad, sink),
            _ => {}
        }
    }
}

/// One pair of a map: the key's lines, the last one followed by " => " and the value, whose further lines go under its
/// first. The key is formatted first with what is left of the limit; a key that passes it ends the text.
fn emit_entry(key: &Reply, item: &Reply, head: &str, pad: &str, sink: &mut Sink) {
    let mut key_sink = Sink::new(sink.left());
    emit_lines(key, "", "", &mut key_sink);
    let whole = !key_sink.full();
    let mut lines = key_sink.lines;
    let last = if whole { lines.pop() } else { None };
    let before = lines.len();
    for (j, line) in lines.iter().enumerate() {
        sink.add(format!("{}{line}", if j == 0 { head } else { pad }));
    }
    let Some(last) = last else {
        return;
    };
    let first = format!("{}{last} => ", if before == 0 { head } else { pad });
    emit_lines(item, &first, &format!("{pad}{}", " ".repeat(last.len() + 4)), sink);
}

/// The reply as the usual client prints it, ending in a newline. With a limit the text stops at the first line that
/// passes it: it is the start of the whole text and a little longer than `max_bytes`, which the caller then cuts.
pub fn format_reply(value: &Reply, max_bytes: usize) -> String {
    let mut sink = Sink::new(max_bytes);
    emit_lines(value, "", "", &mut sink);
    let mut out = sink.lines.join("\n");
    out.push('\n');
    out
}

/// What a call gives.
#[derive(Default, Clone, PartialEq, Eq)]
pub struct Answer {
    /// `None` when the call ran out of time.
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub truncated: bool,
    /// The text on stderr is ksproxy's own and not of the server.
    pub own_stderr: bool,
}

/// The way to the server behind a tunnel: one stream for one call. Whatever ends the call drops the stream, and with
/// it the ssh child.
pub type Connect<'a> =
    Box<dyn FnOnce() -> Pin<Box<dyn Future<Output = io::Result<Box<dyn Duplex>>> + Send>> + Send + 'a>;

pub struct Exchange<'a, S> {
    pub host: &'a str,
    pub port: u16,
    pub tls: bool,
    pub user: Option<&'a str>,
    pub password: Option<&'a str>,
    pub db: u32,
    pub words: &'a [S],
    pub timeout: Duration,
    pub max_bytes: usize,
    /// True ends the call.
    pub stop: watch::Receiver<bool>,
    /// Without it the socket goes to `host` and `port` directly.
    pub connect: Option<Connect<'a>>,
}

fn failure(stderr: impl Into<String>) -> Answer {
    Answer {
        exit_code: Some(1),
        stderr: stderr.into(),
        ..Answer::default()
    }
}

fn timed_out() -> Answer {
    Answer {
        timed_out: true,
        ..Answer::default()
    }
}

struct Step {
    words: Vec<String>,
    /// What the call says when the server does not answer `+OK`; nothing for the command itself.
    failed: String,
}

/// One call: connect (TLS when the target says so, the certificate checked against the host name), AUTH when a password
/// is set, SELECT when db is not 0, then the one command, each sent after the answer to the one before; then the socket
/// is closed. A refused AUTH or SELECT is a fixed text that never repeats the server's answer.
pub async fn exchange<S: AsRef<str>>(options: Exchange<'_, S>) -> Answer {
    let mut steps = Vec::new();
    if let Some(password) = options.password {
        let words = std::iter::once("AUTH").chain(options.user).chain([password]);
        steps.push(Step {
            words: words.map(str::to_owned).collect(),
            failed: AUTH_FAILED.into(),
        });
    }
    if options.db != 0 {
        steps.push(Step {
            words: vec!["SELECT".into(), options.db.to_string()],
            failed: format!("the server did not select database {}\n", options.db),
        });
    }
    steps.push(Step {
        words: options.words.iter().map(|w| w.as_ref().to_owned()).collect(),
        failed: String::new(),
    });
    let mut stop = options.stop;
    if *stop.borrow() {
        return timed_out();
    }
    let stopped = async move {
        // With nobody left who could stop the call, only the time limit ends it.
        if stop.wait_for(|s| *s).await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    let run = session(
        options.host,
        options.port,
        options.tls,
        options.connect,
        &steps,
        options.max_bytes,
    );
    tokio::select! {
        answer = tokio::time::timeout(options.timeout, run) => answer.unwrap_or_else(|_| timed_out()),
        () = stopped => timed_out(),
    }
}

async fn open(host: &str, port: u16, use_tls: bool, connect: Option<Connect<'_>>) -> io::Result<Box<dyn Duplex>> {
    let stream: Box<dyn Duplex> = match connect {
        Some(connect) => connect().await?,
        None => Box::new(connect_tcp(host, port).await?),
    };
    if use_tls {
        tls::connect(stream, host).await
    } else {
        Ok(stream)
    }
}

async fn session(
    host: &str,
    port: u16,
    use_tls: bool,
    connect: Option<Connect<'_>>,
    steps: &[Step],
    max_bytes: usize,
) -> Answer {
    let Ok(mut socket) = open(host, port, use_tls, connect).await else {
        return failure(if use_tls { TLS_FAILED } else { REACH_FAILED });
    };
    let mut reader = ReplyReader::new(max_bytes, MAX_DEPTH);
    let mut chunk = [0; 16 * 1024];
    let mut step = 0;
    if !matches!(steps.first(), Some(first) if written(&mut socket, first).await) {
        return failure(CONNECTION_FAILED);
    }
    loop {
        // What one read brought is read to its end before any of it is answered.
        let mut values = Vec::new();
        while values.is_empty() {
            let n = match socket.read(&mut chunk).await {
                Ok(0) => return failure(CLOSED_EARLY),
                Ok(n) => n,
                // A server that closes without the TLS goodbye has ended its reply, as Node reads it.
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return failure(CLOSED_EARLY),
                Err(_) => return failure(CONNECTION_FAILED),
            };
            let read = reader.push(&chunk[..n]).and_then(|()| {
                while let Some(value) = reader.read()? {
                    values.push(value);
                }
                Ok(())
            });
            match read {
                Ok(()) => {}
                Err(e) if e.overflow => {
                    return Answer {
                        truncated: true,
                        own_stderr: true,
                        ..failure(format!("{OVER_LIMIT} and was cut off\n"))
                    };
                }
                Err(e) => return failure(format!("the reply could not be read: {}\n", e.message)),
            }
        }
        // Each reply is answered as it is read, also when several came at once: the command of the next step is
        // written before the next reply is taken for its answer. A command that cannot be written ends the call, but
        // not before the replies that are here are answered.
        let mut lost = false;
        for value in values {
            if step == steps.len() - 1 {
                return Answer {
                    exit_code: Some(i32::from(matches!(value, Reply::Error(_)))),
                    stdout: format_reply(&value, max_bytes),
                    ..Answer::default()
                };
            }
            if value != Reply::Simple(b"OK".to_vec()) {
                return failure(steps[step].failed.clone());
            }
            step += 1;
            lost |= !written(&mut socket, &steps[step]).await;
        }
        if lost {
            return failure(CONNECTION_FAILED);
        }
    }
}

/// True when the command of the step is on its way.
async fn written(socket: &mut Box<dyn Duplex>, step: &Step) -> bool {
    let Ok(command) = encode_command(&step.words) else {
        return false;
    };
    socket.write_all(&command).await.is_ok() && socket.flush().await.is_ok()
}

/// What it holds of the other side may be a secret, so no message of a failed assert shows it.
impl fmt::Debug for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Answer")
            .field("stdout", &format_args!("*** {} bytes", self.stdout.len()))
            .field("stderr", &format_args!("*** {} bytes", self.stderr.len()))
            .field("exit_code", &self.exit_code)
            .field("timed_out", &self.timed_out)
            .field("truncated", &self.truncated)
            .field("own_stderr", &self.own_stderr)
            .finish()
    }
}

#[cfg(test)]
mod tests;
