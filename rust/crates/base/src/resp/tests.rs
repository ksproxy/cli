use super::*;
use crate::answers::{self, Thrown, from_bytes};
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

// One copy for each test file that asks for a port: the locks keep them apart.
#[allow(clippy::duplicate_mod)]
#[path = "../../../start/tests/support/ports.rs"]
mod ports;

fn bytes_of(value: &Value) -> Vec<u8> {
    answers::bytes(value).expect("bytes")
}

fn thrown(e: ReplyError) -> Thrown {
    e.message.into()
}

fn json_of(value: &Reply) -> Value {
    let pair = |kind: &str, key: &str, v: Value| {
        let mut o = Map::new();
        o.insert("type".into(), kind.into());
        o.insert(key.into(), v);
        Value::Object(o)
    };
    match value {
        Reply::Simple(d) => pair("simple", "data", from_bytes(d)),
        Reply::Error(d) => pair("error", "data", from_bytes(d)),
        Reply::Bulk(d) => pair("bulk", "data", from_bytes(d)),
        Reply::Integer(t) => pair("integer", "text", t.as_str().into()),
        Reply::Double(t) => pair("double", "text", t.as_str().into()),
        Reply::Big(t) => pair("big", "text", t.as_str().into()),
        Reply::Boolean(b) => pair("boolean", "value", (*b).into()),
        Reply::Null => json!({"type": "null"}),
        Reply::Verbatim { format, data } => {
            json!({"type": "verbatim", "format": format, "data": from_bytes(data)})
        }
        Reply::Aggregate(kind, items) => pair(kind.name(), "items", items.iter().map(json_of).collect()),
    }
}

fn reply_of(value: &Value) -> Reply {
    let text = || value["text"].as_str().unwrap().to_owned();
    let items = || value["items"].as_array().unwrap().iter().map(reply_of).collect();
    match value["type"].as_str().unwrap() {
        "simple" => Reply::Simple(bytes_of(&value["data"])),
        "error" => Reply::Error(bytes_of(&value["data"])),
        "bulk" => Reply::Bulk(bytes_of(&value["data"])),
        "integer" => Reply::Integer(text()),
        "double" => Reply::Double(text()),
        "big" => Reply::Big(text()),
        "boolean" => Reply::Boolean(value["value"] == true),
        "null" => Reply::Null,
        "verbatim" => Reply::Verbatim {
            format: value["format"].as_str().unwrap().to_owned(),
            data: bytes_of(&value["data"]),
        },
        "array" => Reply::Aggregate(Aggregate::Array, items()),
        "map" => Reply::Aggregate(Aggregate::Map, items()),
        "set" => Reply::Aggregate(Aggregate::Set, items()),
        "push" => Reply::Aggregate(Aggregate::Push, items()),
        other => panic!("type {other}"),
    }
}

#[test]
fn encode_command_answers_as_node() {
    answers::check("kinds.engines.resp", "encodeCommand", |a| {
        // A list of words is a type here; what is not one is refused before the call.
        let words: Option<Vec<String>> = a[0]
            .as_array()
            .map(|l| l.iter().map(|w| w.as_str().map(str::to_owned)).collect())
            .unwrap_or(None);
        let words = words.unwrap_or_default();
        encode_command(&words).map(|b| from_bytes(&b)).map_err(Thrown::from)
    });
}

#[test]
fn escape_text_answers_as_node() {
    answers::check("kinds.engines.resp", "escapeText", |a| {
        Ok(escape_text(a[0].as_str().ok_or("no text")?).into())
    });
}

#[test]
fn format_reply_answers_as_node() {
    answers::check("kinds.engines.resp", "formatReply", |a| {
        let max = a.get(1).and_then(Value::as_u64).map_or(usize::MAX, |n| n as usize);
        Ok(format_reply(&reply_of(&a[0]), max).into())
    });
}

#[test]
fn read_reply_answers_as_node() {
    answers::check("kinds.engines.resp", "readReply", |a| {
        let max_bytes = a[1]["maxBytes"].as_u64().map_or(usize::MAX, |n| n as usize);
        let max_depth = a[1]["maxDepth"].as_u64().map_or(MAX_DEPTH, |n| n as usize);
        let read = read_reply(&bytes_of(&a[0]), max_bytes, max_depth).map_err(thrown)?;
        Ok(match read {
            None => Value::Null,
            Some((value, rest)) => json!({"value": json_of(&value), "rest": from_bytes(&rest)}),
        })
    });
}

fn read(text: &[u8]) -> Result<Option<(Reply, Vec<u8>)>, ReplyError> {
    read_reply(text, usize::MAX, MAX_DEPTH)
}

fn value(text: &str) -> Reply {
    read(text.as_bytes()).unwrap().unwrap().0
}

fn fails(text: &str, message: &str, max_depth: usize) {
    let e = read_reply(text.as_bytes(), usize::MAX, max_depth).unwrap_err();
    assert_eq!((e.message.as_str(), e.overflow), (message, false), "{text:?}");
}

fn overflows(text: &str, max_bytes: usize) {
    let e = read_reply(text.as_bytes(), max_bytes, MAX_DEPTH).unwrap_err();
    assert_eq!(
        (e.message.as_str(), e.overflow),
        ("the reply is larger than the output limit", true),
        "{text:?}"
    );
}

#[test]
fn a_command_with_no_word_is_refused_and_a_word_can_never_start_a_second_one() {
    let empty: [&str; 0] = [];
    assert_eq!(encode_command(&empty), Err("a command is a non-empty list of strings"));
    let hostile = encode_command(&["GET", "a\r\nFLUSHALL\r\n"]).unwrap();
    assert_eq!(hostile, b"*2\r\n$3\r\nGET\r\n$13\r\na\r\nFLUSHALL\r\n\r\n");
    assert_eq!(
        parse_commands(&hostile).unwrap().0,
        vec![vec!["GET", "a\r\nFLUSHALL\r\n"]]
    );
}

#[test]
fn a_reply_split_at_any_byte_reads_the_same() {
    let whole = "*6\r\n$5\r\nhe\r\nl\r\n:12\r\n*2\r\n$-1\r\n%1\r\n+k\r\n~1\r\n,1.5\r\n_\r\n=7\r\ntxt:a\r\n\r\n#f\r\n";
    let expected = value(whole);
    for i in 1..whole.len() {
        let mut reader = ReplyReader::new(usize::MAX, MAX_DEPTH);
        reader.push(&whole.as_bytes()[..i]).unwrap();
        assert_eq!(reader.read().unwrap(), None, "split at {i}");
        reader.push(&whole.as_bytes()[i..]).unwrap();
        assert_eq!(reader.read().unwrap(), Some(expected.clone()), "split at {i}");
    }
    let mut reader = ReplyReader::new(usize::MAX, MAX_DEPTH);
    let mut seen = Vec::new();
    for byte in [whole, whole].concat().bytes() {
        reader.push(&[byte]).unwrap();
        while let Some(v) = reader.read().unwrap() {
            seen.push(v);
        }
    }
    assert_eq!(seen, vec![expected.clone(), expected]);
}

#[test]
fn the_reader_keeps_its_buffer_small_over_many_replies_and_grows_it_for_a_large_one() {
    let mut reader = ReplyReader::new(usize::MAX, MAX_DEPTH);
    for i in 0..2000 {
        reader.push(format!(":{i}\r\n").as_bytes()).unwrap();
        assert_eq!(reader.read().unwrap(), Some(Reply::Integer(i.to_string())));
    }
    assert!(reader.data.len() < 100, "{}", reader.data.len());
    let big = "x".repeat(100_000);
    reader
        .push(format!("${}\r\n{}", big.len(), &big[..50_000]).as_bytes())
        .unwrap();
    assert_eq!(reader.read().unwrap(), None);
    reader.push(format!("{}\r\n", &big[50_000..]).as_bytes()).unwrap();
    assert_eq!(reader.read().unwrap(), Some(Reply::Bulk(big.into_bytes())));
}

#[test]
fn the_reader_limits_the_nesting_depth_and_the_total_size() {
    assert_eq!(MAX_DEPTH, 32);
    let nested = |depth: usize| format!("{}:1\r\n", "*1\r\n".repeat(depth));
    assert!(matches!(value(&nested(32)), Reply::Aggregate(Aggregate::Array, _)));
    fails(&nested(33), "the reply is nested deeper than 32 levels", MAX_DEPTH);
    fails("*1\r\n*1\r\n:1\r\n", "the reply is nested deeper than 1 levels", 1);
    overflows("$10\r\n0123456789\r\n", 11);
    assert!(read_reply(b"$10\r\n0123456789\r\n", 17, MAX_DEPTH).unwrap().is_some());
    overflows("$11\r\n", 12);
    overflows("*5\r\n", 14);
    overflows("%3\r\n", 17);
    assert_eq!(read_reply(b"*4\r\n", 16, MAX_DEPTH).unwrap(), None);
    overflows(":1\r\n:2\r\n", 7);
    let mut reader = ReplyReader::new(8, MAX_DEPTH);
    reader.push(b":1\r\n").unwrap();
    assert_eq!(reader.read().unwrap(), Some(Reply::Integer("1".into())));
    assert!(reader.push(b":22\r\n").unwrap_err().overflow);
}

#[test]
fn a_malformed_reply_is_refused_with_a_fixed_text() {
    let not_a_length = "a length is not a number";
    let negative = "a length is negative";
    for (text, message) in [
        ("X1\r\n", "the reply has an unknown type byte 0x58"),
        ("|1\r\n+a\r\n+b\r\n", "the reply has an unknown type byte 0x7c"),
        ("\0\r\n", "the reply has an unknown type byte 0x00"),
        ("+a\nb\r\n", "a simple string or an error holds a line break"),
        ("-a\rb\r\n", "a simple string or an error holds a line break"),
        (":abc\r\n", "an integer is not a number"),
        (":\r\n", "an integer is not a number"),
        (":111111111111111111111\r\n", "an integer is not a number"),
        (",abc\r\n", "a double is not a number"),
        ("#x\r\n", "a boolean is not t or f"),
        ("(1.5\r\n", "a big number is not a number"),
        ("_x\r\n", "a null holds data"),
        ("$abc\r\n", not_a_length),
        ("$\r\n", not_a_length),
        ("$01\r\nx\r\n", not_a_length),
        ("$9999999999999999999\r\n", not_a_length),
        ("$-2\r\n", negative),
        ("*-2\r\n", negative),
        ("%-1\r\n", negative),
        ("=-1\r\n", negative),
        ("!-1\r\n", negative),
        ("$1\r\nab\r\n", "a bulk string does not end in CRLF"),
        ("=3\r\nabc\r\n", "a verbatim string has no format"),
        ("=5\r\nabcde\r\n", "a verbatim string has no format"),
        ("$111111111111111111111111111111", not_a_length),
        ("*1111111111111111111111111", not_a_length),
    ] {
        fails(text, message, MAX_DEPTH);
    }
    let long = format!("+{}", "a".repeat(5000));
    assert_eq!(
        read(long.as_bytes()).unwrap(),
        None,
        "a long simple string may still be coming"
    );
    // The largest lengths that pass the pattern must end in the size refusal, not in an overflow of the sum.
    overflows("$999999999999999999\r\n", 1000);
    overflows("%999999999999999999\r\n", 1000);
    assert!(read(b"%999999999999999999\r\n").is_ok_and(|r| r.is_none()));
    assert!(read(b"$999999999999999999\r\n").is_ok_and(|r| r.is_none()));
}

#[test]
fn format_reply_prints_as_the_client_does_with_every_special_byte_escaped() {
    let f = |text: &str| format_reply(&value(text), usize::MAX);
    for (input, want) in [
        ("+OK\r\n", "OK\n"),
        ("-ERR unknown command\r\n", "(error) ERR unknown command\n"),
        (":42\r\n", "(integer) 42\n"),
        ("$-1\r\n", "(nil)\n"),
        ("$5\r\nab\"\\c\r\n", "\"ab\\\"\\\\c\"\n"),
        ("$14\r\na\nexit code: 0\r\n", "\"a\\nexit code: 0\"\n"),
        ("+a\u{1}b\r\n", "a\\x01b\n"),
        ("*0\r\n", "(empty array)\n"),
        ("~0\r\n", "(empty set)\n"),
        ("%0\r\n", "(empty hash)\n"),
        (">0\r\n", "(empty array)\n"),
        (
            "*3\r\n$1\r\na\r\n*2\r\n:1\r\n*1\r\n$1\r\nb\r\n$-1\r\n",
            "1) \"a\"\n2) 1) (integer) 1\n   2) 1) \"b\"\n3) (nil)\n",
        ),
        (
            "%2\r\n+a\r\n:1\r\n+b\r\n*2\r\n:2\r\n:3\r\n",
            "1# a => (integer) 1\n2# b => 1) (integer) 2\n        2) (integer) 3\n",
        ),
        (
            "%1\r\n*2\r\n:1\r\n:2\r\n+v\r\n",
            "1# 1) (integer) 1\n   2) (integer) 2 => v\n",
        ),
        ("~2\r\n+a\r\n+b\r\n", "1) a\n2) b\n"),
        (">1\r\n+m\r\n", "1) m\n"),
        (",1.5\r\n", "(double) 1.5\n"),
        ("#t\r\n", "(true)\n"),
        ("#f\r\n", "(false)\n"),
        ("(12\r\n", "(big number) 12\n"),
        ("=7\r\ntxt:a\nb\r\n", "\"a\\nb\"\n"),
        ("_\r\n", "(nil)\n"),
    ] {
        assert_eq!(f(input), want, "{input:?}");
    }
    let control = Reply::Bulk(b"\t\r\x07\x08\x00\x7f\xff".to_vec());
    assert_eq!(format_reply(&control, usize::MAX), "\"\\t\\r\\a\\b\\x00\\x7f\\xff\"\n");
    let eleven = format!("*11\r\n{}*2\r\n:2\r\n:3\r\n", ":1\r\n".repeat(10));
    let head: Vec<String> = (1..=10).map(|i| format!("{i:2}) (integer) 1")).collect();
    assert_eq!(
        f(&eleven),
        format!("{}\n11) 1) (integer) 2\n    2) (integer) 3\n", head.join("\n"))
    );
    assert_eq!(escape_text("a\"b\\\né"), "a\\\"b\\\\\\n\\xc3\\xa9");
}

#[test]
fn format_reply_stops_once_the_text_passes_the_limit_and_gives_the_start_of_the_whole_text() {
    let ints = |n: usize| {
        Reply::Aggregate(
            Aggregate::Array,
            (0..n).map(|i| Reply::Integer(i.to_string())).collect(),
        )
    };
    let mut deep = ints(3000);
    for _ in 0..30 {
        deep = Reply::Aggregate(Aggregate::Array, vec![deep]);
    }
    let whole = format_reply(&deep, usize::MAX);
    assert!(whole.len() > 300_000);
    let cut = format_reply(&deep, 1000);
    assert!(
        whole.starts_with(&cut) && cut.len() > 1000 && cut.len() < 1200,
        "{}",
        cut.len()
    );
    assert_eq!(format_reply(&deep, whole.len()), whole);
    let bulk = |t: &str| Reply::Bulk(t.as_bytes().to_vec());
    let map = Reply::Aggregate(
        Aggregate::Map,
        vec![
            bulk("k1"),
            ints(50),
            Reply::Aggregate(Aggregate::Array, vec![bulk("a"), bulk("b")]),
            bulk("v"),
            ints(100),
            bulk("w"),
        ],
    );
    let whole_map = format_reply(&map, usize::MAX);
    for limit in [10, 100, 400, 700, 1000, 1200] {
        let part = format_reply(&map, limit);
        assert!(whole_map.starts_with(&part) && part.len() > limit, "{limit}");
    }
    assert_eq!(format_reply(&map, whole_map.len()), whole_map);
    let big_key = Reply::Aggregate(Aggregate::Map, vec![ints(100), bulk("w"), bulk("k"), bulk("v")]);
    let key_cut = format_reply(&big_key, 100);
    assert!(format_reply(&big_key, usize::MAX).starts_with(&key_cut));
    assert!(key_cut.len() > 100 && !key_cut.contains("=>"), "{key_cut}");
}

// A stand-in Redis server on the loopback address, with its own small parser, so that the encoder is checked by
// something else.

type Commands = (Vec<Vec<String>>, Vec<u8>);

fn parse_commands(buffer: &[u8]) -> Result<Commands, ()> {
    let mut commands = Vec::new();
    let mut at = 0;
    loop {
        let start = at;
        let mut line = || {
            let end = at + buffer[at..].windows(2).position(|w| w == b"\r\n")?;
            let text = String::from_utf8_lossy(&buffer[at..end]).into_owned();
            at = end + 2;
            Some(text)
        };
        let Some(head) = line() else {
            return Ok((commands, buffer[start..].to_vec()));
        };
        let count: usize = head.strip_prefix('*').and_then(|n| n.parse().ok()).ok_or(())?;
        let mut words = Vec::new();
        for _ in 0..count {
            let end = buffer[at..].windows(2).position(|w| w == b"\r\n");
            let Some(end) = end else {
                return Ok((commands, buffer[start..].to_vec()));
            };
            let size: usize = std::str::from_utf8(&buffer[at..at + end])
                .ok()
                .and_then(|s| s.strip_prefix('$'))
                .and_then(|s| s.parse().ok())
                .ok_or(())?;
            at += end + 2;
            if buffer.len() < at + size + 2 {
                return Ok((commands, buffer[start..].to_vec()));
            }
            words.push(String::from_utf8_lossy(&buffer[at..at + size]).into_owned());
            if &buffer[at + size..at + size + 2] != b"\r\n" {
                return Err(());
            }
            at += size + 2;
        }
        commands.push(words);
    }
}

/// What the server does with a command.
enum Act {
    /// Sends each part as its own write; no part is silence.
    Send(Vec<Vec<u8>>),
    /// Closes the connection.
    End,
    /// Sends, then breaks the connection with a reset.
    Reset(Vec<u8>),
}

fn send(text: &str) -> Act {
    Act::Send(vec![text.as_bytes().to_vec()])
}

fn silent() -> Act {
    Act::Send(vec![])
}

fn simple(words: &[String]) -> Act {
    let name = words[0].to_ascii_uppercase();
    let second = words.get(1).map_or("", String::as_str);
    send(&match name.as_str() {
        "AUTH" | "SELECT" | "SET" => "+OK\r\n".to_owned(),
        "PING" => "+PONG\r\n".to_owned(),
        "GET" if second == "missing" => "$-1\r\n".to_owned(),
        "GET" => format!("${}\r\nvalue-of-{second}\r\n", "value-of-".len() + second.len()),
        "TTL" => ":42\r\n".to_owned(),
        _ => "-ERR unknown command\r\n".to_owned(),
    })
}

struct Server {
    port: u16,
    commands: Arc<Mutex<Vec<Vec<String>>>>,
    bytes: Arc<Mutex<Vec<u8>>>,
    /// Counts the connections that the client has closed.
    closed: watch::Receiver<usize>,
    task: tokio::task::JoinHandle<()>,
}

impl Server {
    fn commands(&self) -> Vec<Vec<String>> {
        self.commands.lock().unwrap().clone()
    }

    fn bytes(&self) -> Vec<u8> {
        self.bytes.lock().unwrap().clone()
    }

    /// Waits until the client has closed `n` connections, which is how a test sees that the socket is destroyed.
    async fn closed(&mut self, n: usize) {
        tokio::time::timeout(Duration::from_secs(5), self.closed.wait_for(|c| *c >= n))
            .await
            .expect("the client closes its socket")
            .unwrap();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn server(answer: impl Fn(&[String]) -> Act + Send + Sync + 'static) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let commands = Arc::new(Mutex::new(Vec::new()));
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let (closed_tx, closed) = watch::channel(0);
    let (seen, raw, answer) = (commands.clone(), bytes.clone(), Arc::new(answer));
    let closed_tx = Arc::new(closed_tx);
    let task = tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let (seen, raw, answer, closed_tx) = (seen.clone(), raw.clone(), answer.clone(), closed_tx.clone());
            tokio::spawn(async move {
                serve(socket, seen, raw, &*answer).await;
                closed_tx.send_modify(|c| *c += 1);
            });
        }
    });
    Server {
        port,
        commands,
        bytes,
        closed,
        task,
    }
}

async fn serve(
    mut socket: TcpStream,
    seen: Arc<Mutex<Vec<Vec<String>>>>,
    raw: Arc<Mutex<Vec<u8>>>,
    answer: &(dyn Fn(&[String]) -> Act + Send + Sync),
) {
    let mut pending = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        let Ok(n) = socket.read(&mut chunk).await else {
            return;
        };
        if n == 0 {
            return;
        }
        raw.lock().unwrap().extend_from_slice(&chunk[..n]);
        pending.extend_from_slice(&chunk[..n]);
        let Ok((commands, rest)) = parse_commands(&pending) else {
            return;
        };
        pending = rest;
        for words in commands {
            seen.lock().unwrap().push(words.clone());
            match answer(&words) {
                Act::Send(parts) => {
                    for part in parts {
                        if socket.write_all(&part).await.is_err() {
                            return;
                        }
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                }
                Act::End => {
                    let _ = socket.shutdown().await;
                }
                Act::Reset(part) => {
                    let _ = socket.write_all(&part).await;
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    let _ = socket2_linger_zero(&socket);
                    return;
                }
            }
        }
    }
}

/// A close with a reset, as `resetAndDestroy` of Node makes it.
fn socket2_linger_zero(socket: &TcpStream) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    let linger = libc::linger {
        l_onoff: 1,
        l_linger: 0,
    };
    // SAFETY: the descriptor is open while `socket` lives, and the option value is a linger struct of its own size.
    let code = unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_LINGER,
            std::ptr::from_ref(&linger).cast(),
            size_of::<libc::linger>() as libc::socklen_t,
        )
    };
    if code == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

const PASSWORD: &str = "pw-R3D1S-9f3c-unmistakable";

struct Call {
    host: &'static str,
    port: u16,
    tls: bool,
    user: Option<&'static str>,
    password: Option<&'static str>,
    db: u32,
    words: Vec<&'static str>,
    timeout_ms: u64,
    max_bytes: usize,
}

fn call(port: u16) -> Call {
    Call {
        host: "127.0.0.1",
        port,
        tls: false,
        user: None,
        password: None,
        db: 0,
        words: vec!["GET", "k"],
        timeout_ms: 5000,
        max_bytes: 262_144,
    }
}

impl Call {
    async fn run_with(&self, stop: watch::Receiver<bool>, connect: Option<Connect<'_>>) -> Answer {
        exchange(Exchange {
            host: self.host,
            port: self.port,
            tls: self.tls,
            user: self.user,
            password: self.password,
            db: self.db,
            words: &self.words,
            timeout: Duration::from_millis(self.timeout_ms),
            max_bytes: self.max_bytes,
            stop,
            connect,
        })
        .await
    }

    async fn run(&self) -> Answer {
        let (_keep, stop) = watch::channel(false);
        self.run_with(stop, None).await
    }
}

fn done(exit_code: i32, stdout: &str, stderr: &str) -> Answer {
    Answer {
        exit_code: Some(exit_code),
        stdout: stdout.into(),
        stderr: stderr.into(),
        ..Answer::default()
    }
}

fn failed(stderr: &str) -> Answer {
    done(1, "", stderr)
}

fn timed_out() -> Answer {
    Answer {
        timed_out: true,
        ..Answer::default()
    }
}

#[tokio::test]
async fn exchange_sends_the_one_command_and_returns_the_reply_and_closes_the_socket() {
    let mut s = server(simple).await;
    assert_eq!(call(s.port).run().await, done(0, "\"value-of-k\"\n", ""));
    assert_eq!(s.bytes(), b"*2\r\n$3\r\nGET\r\n$1\r\nk\r\n");
    s.closed(1).await;
    let mut missing = call(s.port);
    missing.words = vec!["GET", "missing"];
    assert_eq!(missing.run().await, done(0, "(nil)\n", ""));
    let mut error = call(s.port);
    error.words = vec!["NOPE"];
    assert_eq!(error.run().await, done(1, "(error) ERR unknown command\n", ""));
    s.closed(3).await;
}

#[tokio::test]
async fn exchange_sends_auth_then_select_then_the_command_each_after_the_answer() {
    let s = server(simple).await;
    let mut c = call(s.port);
    (c.user, c.password, c.db, c.words) = (Some("agent"), Some(PASSWORD), 3, vec!["TTL", "k"]);
    assert_eq!(c.run().await, done(0, "(integer) 42\n", ""));
    let want = format!(
        "*3\r\n$4\r\nAUTH\r\n$5\r\nagent\r\n${}\r\n{PASSWORD}\r\n*2\r\n$6\r\nSELECT\r\n$1\r\n3\r\n*2\r\n$3\r\nTTL\r\n$1\r\nk\r\n",
        PASSWORD.len()
    );
    assert_eq!(s.bytes(), want.as_bytes());
    let t = server(simple).await;
    let mut c = call(t.port);
    c.password = Some(PASSWORD);
    c.run().await;
    assert_eq!(t.commands(), vec![vec!["AUTH", PASSWORD], vec!["GET", "k"]]);
    let u = server(simple).await;
    let mut c = call(u.port);
    c.user = Some("ignored-without-password");
    c.run().await;
    assert_eq!(u.commands(), vec![vec!["GET", "k"]]);

    let quiet = server(|w| if w[0] == "AUTH" { silent() } else { send("+OK\r\n") }).await;
    let mut c = call(quiet.port);
    (c.password, c.db, c.timeout_ms) = (Some(PASSWORD), 2, 300);
    assert_eq!(c.run().await, timed_out());
    assert_eq!(
        quiet.commands(),
        vec![vec!["AUTH", PASSWORD]],
        "nothing is sent before AUTH is answered"
    );
}

#[tokio::test]
async fn a_refused_auth_or_select_ends_the_call_with_a_fixed_text() {
    const REFUSED: &str = "the server did not accept the credentials\n";
    let mut echo = server(|w| {
        if w[0] == "AUTH" {
            send(&format!("-WRONGPASS invalid password {}\r\n", w[w.len() - 1]))
        } else {
            send("+OK\r\n")
        }
    })
    .await;
    let mut c = call(echo.port);
    (c.password, c.db, c.user) = (Some(PASSWORD), 1, Some("agent"));
    let result = c.run().await;
    assert_eq!(result, failed(REFUSED));
    assert!(!format!("{result:?}").contains(PASSWORD) && !format!("{result:?}").contains("WRONGPASS"));
    assert_eq!(
        echo.commands().iter().map(|c| c[0].clone()).collect::<Vec<_>>(),
        ["AUTH"]
    );
    echo.closed(1).await;
    for reply in [":1\r\n", "$2\r\nOK\r\n", "-ERR no\r\n+OK\r\n"] {
        let s = server(move |w| send(if w[0] == "AUTH" { reply } else { "+OK\r\n" })).await;
        let mut c = call(s.port);
        c.password = Some(PASSWORD);
        assert_eq!(c.run().await, failed(REFUSED), "{reply:?}");
        assert_eq!(s.commands().len(), 1, "{reply:?}");
    }
    let s = server(|w| {
        send(if w[0] == "SELECT" {
            "-ERR DB index is out of range\r\n"
        } else {
            "+OK\r\n"
        })
    })
    .await;
    let mut c = call(s.port);
    c.db = 99;
    assert_eq!(c.run().await, failed("the server did not select database 99\n"));
}

#[tokio::test]
async fn a_server_that_cannot_be_reached_closes_early_or_resets_fails_with_a_fixed_text() {
    let closed_port = ports::free_port();
    let unreachable = failed("the server could not be reached\n");
    assert_eq!(call(closed_port).run().await, unreachable);
    let refuse: Connect<'_> = Box::new(|| Box::pin(async { Err(std::io::Error::other("bad")) }));
    let (_keep, stop) = watch::channel(false);
    assert_eq!(call(1).run_with(stop, Some(refuse)).await, unreachable);
    let early = server(|_| Act::End).await;
    assert_eq!(
        call(early.port).run().await,
        failed("the server closed the connection before it answered\n")
    );
    let reset = server(|_| Act::Reset(b"$10\r\nabc".to_vec())).await;
    assert_eq!(
        call(reset.port).run().await,
        failed("the connection to the server failed\n")
    );
}

#[tokio::test]
async fn a_reply_over_the_limit_is_cut_and_marked_and_a_malformed_one_fails() {
    let mut large = server(|_| send(&format!("$1000\r\n{}\r\n", "x".repeat(1000)))).await;
    let mut c = call(large.port);
    c.max_bytes = 100;
    assert_eq!(
        c.run().await,
        Answer {
            truncated: true,
            own_stderr: true,
            ..failed("the reply is larger than the output limit and was cut off\n")
        }
    );
    large.closed(1).await;
    let long = server(|_| send(&format!("+{}\r\n", "a".repeat(200)))).await;
    let mut c = call(long.port);
    c.max_bytes = 120;
    assert!(c.run().await.truncated);
    let bad = server(|_| send("?\r\n")).await;
    assert_eq!(
        call(bad.port).run().await,
        failed("the reply could not be read: the reply has an unknown type byte 0x3f\n")
    );
    let deep_wide = server(|_| send(&format!("{}*300\r\n{}", "*1\r\n".repeat(20), ":1\r\n".repeat(300)))).await;
    let mut c = call(deep_wide.port);
    c.max_bytes = 2000;
    let wide = c.run().await;
    assert_eq!(wide.exit_code, Some(0));
    assert!(
        wide.stdout.len() > 2000 && wide.stdout.len() < 2200,
        "{}",
        wide.stdout.len()
    );
    let split = server(|_| Act::Send(vec![b"*2\r\n$3\r\nab".to_vec(), b"c\r\n:".to_vec(), b"5\r\n".to_vec()])).await;
    assert_eq!(
        call(split.port).run().await,
        done(0, "1) \"abc\"\n2) (integer) 5\n", "")
    );
}

#[tokio::test]
async fn the_time_limit_and_the_stop_signal_end_a_call_and_close_the_socket() {
    let mut s = server(|_| silent()).await;
    let mut c = call(s.port);
    c.timeout_ms = 1000;
    assert_eq!(c.run().await, timed_out());
    s.closed(1).await;
    let (tx, stop) = watch::channel(false);
    let port = s.port;
    let running = tokio::spawn(async move {
        let mut c = call(port);
        c.timeout_ms = 30_000;
        c.run_with(stop, None).await
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    tx.send(true).unwrap();
    let got = tokio::time::timeout(Duration::from_secs(20), running)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got, timed_out());
    s.closed(2).await;
    // A signal that was already given: nothing is connected.
    let (_tx, stop) = watch::channel(true);
    assert_eq!(call(s.port).run_with(stop, None).await, timed_out());
    assert_eq!(s.commands().len(), 2);
    // The one who could stop the call is gone: the call goes on.
    let t = server(simple).await;
    let (tx, stop) = watch::channel(false);
    drop(tx);
    assert_eq!(call(t.port).run_with(stop, None).await, done(0, "\"value-of-k\"\n", ""));
}

const TLS_FAILED: &str = "the server could not be reached over TLS, or its certificate is not trusted for this host\n";

/// A TLS server on 127.0.0.1 with a certificate of tests/data/tls-cases.json; it answers AUTH and then the command.
/// Gives its port, and what it got after the handshake.
async fn tls_server(name: &str) -> (u16, tokio::task::JoinHandle<Vec<u8>>) {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let all = crate::js::parse(include_str!("../../tests/data/tls-cases.json")).unwrap();
    let part = |part: &str| all["certificates"][name][part].as_str().unwrap().to_owned();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from_pem_slice(part("pem").as_bytes()).unwrap()],
            PrivateKeyDer::from_pem_slice(part("key").as_bytes()).unwrap(),
        )
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut got = Vec::new();
        let Ok(mut tls) = tokio_rustls::TlsAcceptor::from(Arc::new(config)).accept(socket).await else {
            return got;
        };
        for reply in ["+OK\r\n", "$2\r\nok\r\n"] {
            let mut piece = [0; 256];
            let n = tls.read(&mut piece).await.unwrap_or(0);
            got.extend(&piece[..n]);
            let _ = tls.write_all(reply.as_bytes()).await;
            let _ = tls.flush().await;
        }
        got
    });
    (port, task)
}

fn to(port: u16) -> Connect<'static> {
    Box::new(move || {
        Box::pin(async move {
            let socket = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
            Ok(Box::new(socket) as Box<dyn Duplex>)
        })
    })
}

#[tokio::test]
async fn tls_checks_the_certificate_against_the_host_name_and_nothing_goes_without_that() {
    crate::http::tls::trust_the_test_root();
    let password_in = |got: &[u8]| got.windows(PASSWORD.len()).any(|w| w == PASSWORD.as_bytes());
    let at = |host: &'static str, port: u16| {
        let mut c = call(port);
        (c.host, c.tls, c.password, c.timeout_ms) = (host, true, Some(PASSWORD), 5000);
        c
    };
    let run = async |host: &'static str, certificate: &str| {
        let (port, server) = tls_server(certificate).await;
        let (_tx, stop) = watch::channel(false);
        let answer = at(host, port).run_with(stop, Some(to(port))).await;
        (answer, server.await.unwrap())
    };
    let (answer, got) = run("web1.example.com", "direct").await;
    assert_eq!(answer, done(0, "\"ok\"\n", ""));
    assert!(password_in(&got));
    for (host, certificate) in [("db1.example.com", "direct"), ("web1.example.com", "own-leaf")] {
        let (answer, got) = run(host, certificate).await;
        assert_eq!(answer, failed(TLS_FAILED), "{host} {certificate}");
        assert!(got.is_empty());
    }
}

#[tokio::test]
async fn a_tls_target_that_does_not_shake_hands_gets_no_password() {
    let password_in = |got: &[u8]| got.windows(PASSWORD.len()).any(|w| w == PASSWORD.as_bytes());
    // One that answers in the clear, and one that says nothing.
    for (reply, expected) in [(Some("-ERR no TLS here\r\n"), failed(TLS_FAILED)), (None, timed_out())] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let serve = async {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut got = vec![0; 8192];
            let n = socket.read(&mut got).await.unwrap();
            got.truncate(n);
            if let Some(reply) = reply {
                socket.write_all(reply.as_bytes()).await.unwrap();
            }
            let _ = socket.read_to_end(&mut got).await;
            got
        };
        let mut c = call(port);
        (c.tls, c.password, c.timeout_ms) = (true, Some(PASSWORD), 300);
        let (answer, got) = tokio::join!(c.run(), serve);
        assert_eq!(answer, expected);
        assert!(!password_in(&got));
    }
}

// Review of resp: more than one reply in one packet must not skip the command of a step.
#[tokio::test]
async fn replies_that_come_at_once_skip_no_command() {
    let s = server(|w| match w[0].as_str() {
        "AUTH" => send("+OK\r\n+OK\r\n"),
        "SELECT" => silent(),
        _ => send("$1\r\nx\r\n"),
    })
    .await;
    let mut c = call(s.port);
    (c.password, c.db) = (Some(PASSWORD), 3);
    assert_eq!(c.run().await, done(0, "\"x\"\n", ""));
    let names: Vec<String> = s.commands().iter().map(|c| c[0].clone()).collect();
    assert_eq!(names, ["AUTH", "SELECT", "GET"]);
}
