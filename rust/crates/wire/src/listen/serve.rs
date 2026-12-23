//! One connection of the listener: its requests, one after the other. Each is checked in a fixed order before its body
//! is read, then its one message goes to the handler.

use super::address::host_key;
use super::{Handed, Served, Shared, client_name};
use crate::http::{Bad, Expect, Head, Parser, Part};
use crate::token::{Verdict, check_token, note_use};
use crate::unix::PIECE;
use ksp_base::traits::Boxed;
use ksp_base::{js, time};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout, timeout_at};

/// What Node adds to the time that an idle connection may stay open.
const IDLE_BUFFER: Duration = Duration::from_millis(1000);
/// How long a closing connection is still read: until nothing came for `QUIET`, and at most `LINGER`.
const QUIET: Duration = Duration::from_millis(50);
const LINGER: Duration = Duration::from_millis(1000);
/// The most pieces of it while many places are taken.
const PIECES: usize = 16;
const BUSY: &str = "too many calls at once; try again soon";

/// An answer. A refusal is plain text, and the connection is closed after it, so a body that was not read is not read
/// later.
struct Reply {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: String,
    refusal: bool,
}

fn refuse(status: u16, text: &str) -> Reply {
    refuse_with(status, text, None)
}

fn refuse_with(status: u16, text: &str, header: Option<(&'static str, &str)>) -> Reply {
    let mut headers: Vec<_> = header.map(|(name, value)| (name, value.into())).into_iter().collect();
    headers.push(("Content-Type", "text/plain; charset=utf-8".into()));
    headers.push(("Content-Length", text.len().to_string()));
    headers.push(("Connection", "close".into()));
    Reply {
        status,
        headers,
        body: text.into(),
        refusal: true,
    }
}

fn busy() -> Reply {
    refuse_with(503, BUSY, Some(("Retry-After", "1")))
}

// The JSON-RPC answer, or 202 without a body when there is none.
fn answer(reply: Option<&Value>) -> Reply {
    let Some(value) = reply else {
        return Reply {
            status: 202,
            headers: vec![("Content-Length", "0".into())],
            body: String::new(),
            refusal: false,
        };
    };
    let failed = value.get("error").is_some() && value.get("id").is_some_and(Value::is_null);
    let body = js::stringify(value);
    Reply {
        status: if failed { 400 } else { 200 },
        headers: vec![
            ("Content-Type", "application/json".into()),
            ("Content-Length", body.len().to_string()),
        ],
        body,
        refusal: false,
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        417 => "Expectation Failed",
        421 => "Misdirected Request",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        _ => "Bad Request",
    }
}

// `Date.prototype.toUTCString`, as the header has it.
fn date_text(ms: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let at = time::utc(ms);
    let of = |names: &[&'static str], index: i64| {
        let index = usize::try_from(index).unwrap_or_default();
        names.get(index).copied().unwrap_or_default()
    };
    let day = of(
        &DAYS,
        time::days_since_1970(at.year, at.month.into(), at.day.into()).rem_euclid(7),
    );
    let month = of(&MONTHS, i64::from(at.month) - 1);
    format!(
        "{day}, {:02} {month} {:04} {:02}:{:02}:{:02} GMT",
        at.day, at.year, at.hour, at.minute, at.second
    )
}

// The project that a path names, with the environment to serve it: /mcp and /p/default/mcp are the default, /p/NAME/mcp
// is NAME, only when this listener serves it. A query is passed over.
fn served_project<'a>(url: &str, shared: &'a Shared) -> Option<(String, &'a Served)> {
    let path = url.split('?').next().unwrap_or_default();
    let name = match path {
        "/mcp" => None,
        _ => {
            let name = path.strip_prefix("/p/")?.strip_suffix("/mcp")?;
            if name.is_empty() || name.contains('/') {
                return None;
            }
            Some(name).filter(|name| *name != ksp_base::paths::PROJECT_DEFAULT)
        }
    };
    let served = shared.projects.get(&name.map(str::to_owned))?;
    Some((name.unwrap_or(ksp_base::paths::PROJECT_DEFAULT).into(), served))
}

// `/^bearer +(\S+)$/i`.
fn bearer_of(header: Option<&str>) -> Option<&str> {
    let (scheme, rest) = header?.split_at_checked(6)?;
    let token = rest.trim_start_matches(' ');
    let is_bearer = scheme.eq_ignore_ascii_case("bearer") && token.len() < rest.len();
    (is_bearer && !token.is_empty() && !token.contains(js::is_space)).then_some(token)
}

fn token_text(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Wrong => "the token is wrong",
        Verdict::Revoked => "the token was revoked",
        Verdict::Expired => "the token expired",
        Verdict::Unreadable => "the token file cannot be read",
        Verdict::Missing | Verdict::Ok => "the request has no token",
    }
}

/// Why a connection ends.
enum End {
    /// A request that Node answers with a status alone.
    Status(u16),
    /// Without an answer.
    Cut,
}

impl From<Bad> for End {
    fn from(bad: Bad) -> End {
        End::Status(bad.status())
    }
}

/// What the reading of one request came to.
enum Read {
    Reply(Reply),
    /// The answer is written already.
    Answered,
    /// The message was handed on: its answer.
    Running(Running),
}

// A call that was handed on. When its connection ends before it, by its client or by the close of the listener, it goes
// on: it may have changed something already, and its entry in the log comes at its end.
struct Running {
    call: Boxed<'static, (Option<Value>, Answering)>,
    ended: bool,
}

impl Running {
    async fn reply(&mut self) -> (Option<Value>, Answering) {
        let reply = (&mut self.call).await;
        self.ended = true;
        reply
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // One that panicked is not asked again.
        if !self.ended
            && !std::thread::panicking()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(std::mem::replace(&mut self.call, Box::pin(std::future::pending())));
        }
    }
}

// An answer that is still to be written; a close waits for it.
struct Answering(Arc<Shared>);

impl Answering {
    fn new(shared: Arc<Shared>) -> Answering {
        shared.answering.send_modify(|answering| *answering += 1);
        Answering(shared)
    }
}

impl Drop for Answering {
    fn drop(&mut self) {
        self.0.answering.send_modify(|answering| *answering -= 1);
    }
}

// The check of a token, on a thread of its own: None lets the request in. One that fails inside lets nothing in.
async fn off_thread(check: impl FnOnce() -> Result<Option<Reply>, End> + Send + 'static) -> Result<Option<Reply>, End> {
    tokio::task::spawn_blocking(check).await.unwrap_or(Err(End::Cut))
}

struct Connection<S> {
    stream: S,
    shared: Arc<Shared>,
    from: String,
    parser: Parser,
    // What came and was not used yet.
    buffer: Vec<u8>,
}

/// Serves a connection that has its place.
pub(super) async fn connection(shared: Arc<Shared>, stream: TcpStream, from: String) {
    stream.set_nodelay(true).ok();
    match shared.tls.clone() {
        None => talk(shared, stream, from).await,
        Some(tls) => {
            if let Ok(Ok(stream)) = timeout(shared.limits.request, tls.accept(stream)).await {
                talk(shared, stream, from).await;
            }
        }
    }
}

async fn talk<S: AsyncRead + AsyncWrite + Unpin>(shared: Arc<Shared>, stream: S, from: String) {
    let mut connection = Connection {
        stream,
        shared,
        from,
        parser: Parser::new(),
        buffer: Vec::new(),
    };
    let end = connection.requests().await;
    if let End::Status(status) = end {
        let text = format!("HTTP/1.1 {status} {}\r\nConnection: close\r\n\r\n", reason(status));
        connection.stream.write_all(text.as_bytes()).await.ok();
    }
    connection.hang_up().await;
}

impl<S: AsyncRead + AsyncWrite + Unpin> Connection<S> {
    // Every request of the connection, until one ends it.
    async fn requests(&mut self) -> End {
        let limits = self.shared.limits.clone();
        let mut deadline = Instant::now() + limits.request;
        loop {
            if let Err(end) = self.exchange(deadline).await {
                return end;
            }
            if self.buffer.is_empty() && self.parser.at_rest() {
                let more = timeout(limits.idle + IDLE_BUFFER, self.fill()).await;
                if more != Ok(true) {
                    return End::Cut;
                }
            }
            deadline = Instant::now() + limits.request;
        }
    }

    // One request and its answer. An error ends the connection; so does an answer that says so.
    async fn exchange(&mut self, deadline: Instant) -> Result<(), End> {
        let read = async {
            let head = self.head().await?;
            let (is_head, keep) = (head.method == "HEAD", head.keep_alive);
            Ok((self.request(*head).await?, is_head, keep))
        };
        let read = timeout_at(deadline, read).await.unwrap_or(Err(End::Status(408)));
        let (read, is_head, keep) = read?;
        // Held until the answer is written.
        let mut _answering = None;
        let reply = match read {
            Read::Reply(reply) => reply,
            Read::Answered if keep => return Ok(()),
            Read::Answered => return Err(End::Cut),
            Read::Running(mut running) => tokio::select! {
                biased;
                (reply, answering) = running.reply() => {
                    _answering = Some(answering);
                    answer(reply.as_ref())
                }
                () = self.left() => return Err(End::Cut),
            },
        };
        let keep = keep && !reply.refusal;
        self.write(&reply, is_head, keep).await?;
        if keep { Ok(()) } else { Err(End::Cut) }
    }

    async fn write(&mut self, reply: &Reply, is_head: bool, keep: bool) -> Result<(), End> {
        let mut text = format!("HTTP/1.1 {} {}\r\n", reply.status, reason(reply.status));
        for (name, value) in &reply.headers {
            text += &format!("{name}: {value}\r\n");
        }
        text += &format!("Date: {}\r\n", date_text(time::now_ms()));
        if keep {
            let idle = self.shared.limits.idle.as_secs();
            text += &format!("Connection: keep-alive\r\nKeep-Alive: timeout={idle}\r\n");
        } else if !reply.refusal {
            text += "Connection: close\r\n";
        }
        // Node writes the answer to another Expect by itself, in chunks.
        let chunked = reply.status == 417;
        if chunked && !is_head {
            text += "Transfer-Encoding: chunked\r\n";
        }
        text += "\r\n";
        if !is_head {
            text += if chunked { "0\r\n\r\n" } else { &reply.body };
        }
        self.stream.write_all(text.as_bytes()).await.map_err(|_| End::Cut)?;
        self.stream.flush().await.map_err(|_| End::Cut)
    }

    // Reads one more piece; false at the end of the stream.
    async fn fill(&mut self) -> bool {
        self.buffer.reserve(PIECE);
        self.stream.read_buf(&mut self.buffer).await.is_ok_and(|read| read > 0)
    }

    // Returns once the client has left. What it sends meanwhile waits, up to one piece.
    async fn left(&mut self) {
        while self.buffer.len() < PIECE {
            if !self.fill().await {
                return;
            }
        }
        std::future::pending().await
    }

    // The next part of what is there already.
    fn part_there(&mut self, body: &mut Vec<u8>) -> Result<Option<Part>, Bad> {
        let (used, part) = self.parser.next(&self.buffer)?;
        let mut used: Vec<u8> = self.buffer.drain(..used).collect();
        if let Some(Part::Data(size)) = part {
            body.append(&mut used.split_off(used.len().saturating_sub(size)));
        }
        Ok(part)
    }

    async fn part(&mut self, body: &mut Vec<u8>) -> Result<Part, End> {
        loop {
            if let Some(part) = self.part_there(body)? {
                return Ok(part);
            }
            if !self.fill().await {
                return Err(if self.parser.at_rest() {
                    End::Cut
                } else {
                    End::Status(400)
                });
            }
        }
    }

    async fn head(&mut self) -> Result<Box<Head>, End> {
        // It is the first part.
        loop {
            if let Part::Head(head) = self.part(&mut Vec::new()).await? {
                return Ok(head);
            }
        }
    }

    // The body, or None as soon as it is over `most` bytes; the reading stops there. What came with its end is looked at
    // too: as in Node, bytes there that are no request refuse this one, before it runs.
    async fn body(&mut self, most: usize) -> Result<Option<Vec<u8>>, End> {
        let mut body = Vec::new();
        while !matches!(self.part(&mut body).await?, Part::End) {
            if body.len() > most {
                return Ok(None);
            }
        }
        self.parser.look_ahead(&self.buffer)?;
        Ok(Some(body))
    }

    // The answer of Node to an Expect that is not 100-continue, whatever else the request says. Its body is read and
    // dropped after it.
    async fn unexpected(&mut self, head: &Head) -> Result<Read, End> {
        let reply = Reply {
            status: 417,
            headers: Vec::new(),
            body: String::new(),
            refusal: false,
        };
        self.write(&reply, head.method == "HEAD", head.keep_alive).await?;
        let mut dropped = Vec::new();
        while !matches!(self.part(&mut dropped).await?, Part::End) {
            dropped.clear();
        }
        Ok(Read::Answered)
    }

    // One request, checked in this order: the path and the project, the method, an Origin header, the Host header, the
    // block of the address, the token, the number of running calls, the content type, the size of the body; then the
    // message.
    async fn request(&mut self, head: Head) -> Result<Read, End> {
        let expect = head.expect();
        if head.method == "CONNECT" {
            return Err(End::Cut);
        }
        if expect == Expect::Other {
            return self.unexpected(&head).await;
        }
        let shared = self.shared.clone();
        let refused = |reply: Reply| Ok(Read::Reply(reply));
        let Some((project, served)) = served_project(&head.url, &shared) else {
            return refused(refuse(404, "not served here"));
        };
        if head.method != "POST" {
            return refused(refuse_with(405, "only POST is served here", Some(("Allow", "POST"))));
        }
        if head.origin.is_some() {
            return refused(refuse(403, "a request with an Origin header is refused"));
        }
        let default_port = if shared.tls.is_some() { "443" } else { "80" };
        let host = head.host.and_then(|host| host_key(&host, default_port));
        if host.is_none_or(|host| !shared.hosts.contains(&host)) {
            return refused(refuse(421, "the Host header does not name this listener"));
        }
        let at = (shared.now)();
        if let Some(refusal) = self.admit(head.authorization, at).await? {
            return refused(refusal);
        }
        let limits = &shared.limits;
        if *shared.running.borrow() >= limits.max_calls {
            return refused(busy());
        }
        let content_type = head.content_type.unwrap_or_default();
        let media_type = content_type.split(';').next().unwrap_or_default();
        if js::lower(js::trim(media_type)) != "application/json" {
            return refused(refuse(415, "the body must be application/json"));
        }
        let too_large = || refuse(413, &format!("the body is over {} bytes", limits.max_body));
        if head.content_length.is_some_and(|size| size > limits.max_body as u64) {
            return refused(too_large());
        }
        if expect == Expect::Continue {
            let told = self.stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").await;
            told.map_err(|_| End::Cut)?;
            self.stream.flush().await.map_err(|_| End::Cut)?;
        }
        let Some(body) = self.body(limits.max_body).await? else {
            return refused(too_large());
        };
        let Ok(message) = js::parse(&String::from_utf8_lossy(&body)) else {
            let error = json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "Parse error"}});
            return refused(answer(Some(&error)));
        };
        // Other calls may have started while the body came: a place is taken as the message is handed on.
        let Some(place) = Place::take(&shared) else {
            return refused(busy());
        };
        let program = client_name(Some(&json!({"name": head.user_agent})));
        let (client, event) = {
            let mut book = shared.book();
            book.named(&self.from, &super::named_by(&message), &program, at);
            book.called(&self.from, &project, at)
        };
        shared.changed();
        shared.tell(event).map_err(|_| End::Cut)?;
        let call = (shared.handle)(Handed {
            message,
            env: served.env.clone(),
            only: served.only.clone(),
            origin: super::origin(&self.from, &client),
            stop: shared.stop.subscribe(),
        });
        let answering = self.shared.clone();
        Ok(Read::Running(Running {
            call: Box::pin(async move {
                let reply = call.await;
                // Counted before the place is given back, so that a close sees the one or the other.
                let answering = Answering::new(answering);
                drop(place);
                (reply, answering)
            }),
            ended: false,
        }))
    }

    // The block of the address and its token: None lets the request in. One request after the other, as in Node: no two
    // at the same time get past the limit of wrong tokens. The files are read on a thread of their own, and one that
    // hangs there holds no second one.
    async fn admit(&self, authorization: Option<String>, at: i64) -> Result<Option<Reply>, End> {
        let turn = self.shared.turn.clone().lock_owned().await;
        let (shared, from) = (self.shared.clone(), self.from.clone());
        off_thread(move || {
            let _turn = turn;
            let blocked = shared.book().blocked_ms(&from, at);
            if blocked > 0 {
                let seconds = (blocked as u64).div_ceil(1000).to_string();
                let text = "too many wrong tokens from this address; try again later";
                return Ok(Some(refuse_with(429, text, Some(("Retry-After", &seconds)))));
            }
            let verdict = check_token(&shared.env, bearer_of(authorization.as_deref()), at);
            if verdict == Verdict::Ok {
                note_use(&shared.env, Some(&from), at);
                return Ok(None);
            }
            if verdict == Verdict::Wrong {
                let event = shared.book().wrong(&from, at);
                shared.changed();
                shared.tell(event).map_err(|_| End::Cut)?;
            }
            let header = Some(("WWW-Authenticate", "Bearer"));
            Ok(Some(refuse_with(401, token_text(verdict), header)))
        })
        .await
    }

    // Ends our side, and the connection with the drop.
    async fn hang_up(&mut self) {
        self.stream.shutdown().await.ok();
        // What comes after the close would break the connection for a client that did not read its answer yet: it is
        // read until nothing came for a moment, and never for long. While many places are taken, only what is there.
        let until = Instant::now() + LINGER;
        for piece in 0.. {
            self.buffer.clear();
            let (now, crowded) = (Instant::now(), self.crowded());
            // The time is looked at here too: a read that never waits would never let it end.
            if now >= until || crowded && piece >= PIECES {
                break;
            }
            let quiet = now + if crowded { Duration::ZERO } else { QUIET };
            if timeout_at(until.min(quiet), self.fill()).await != Ok(true) {
                break;
            }
        }
    }

    // Whether half of the places are taken, of all or of this address.
    fn crowded(&self) -> bool {
        let (book, limits) = (self.shared.book(), &self.shared.limits);
        2 * book.open() >= limits.max_connections || 2 * book.open_of(&self.from) >= limits.max_per_address
    }
}

/// A place among the running calls, from the moment that a message is handed on until its answer is there, also when
/// its client has gone: the call goes on in its session, so this limit is what bounds such calls.
struct Place(Arc<Shared>);

impl Place {
    fn take(shared: &Arc<Shared>) -> Option<Place> {
        let most = shared.limits.max_calls;
        let taken = shared.running.send_if_modified(|running| {
            let free = *running < most;
            *running += usize::from(free);
            free
        });
        taken.then(|| Place(shared.clone()))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.0.running.send_modify(|running| *running -= 1);
    }
}

#[cfg(test)]
mod tests {
    use super::super::Limits;
    use super::super::tests::server::world;
    use super::*;
    use std::io;
    use std::pin::Pin;
    use std::task::{Context, Poll};
    use tokio::io::ReadBuf;

    #[test]
    fn the_date_is_the_text_of_the_header() {
        assert_eq!(date_text(0), "Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(date_text(1_795_341_607_123), "Sun, 22 Nov 2026 10:00:07 GMT");
        assert_eq!(date_text(951_827_696_000), "Tue, 29 Feb 2000 12:34:56 GMT");
    }

    #[test]
    fn a_bearer_has_one_word_after_spaces() {
        for (header, token) in [
            ("Bearer x", Some("x")),
            ("bEARER   x.y", Some("x.y")),
            ("Bearer", None),
            ("Bearer ", None),
            ("Bearerx", None),
            ("Bearer\tx", None),
            ("Bearer x y", None),
            ("Bearer x\u{a0}", None),
            ("Basic x", None),
            ("é", None),
            ("Beareé x", None),
        ] {
            assert_eq!(bearer_of(Some(header)), token, "{header}");
        }
        assert_eq!(bearer_of(None), None);
    }

    #[tokio::test]
    async fn a_check_that_fails_inside_lets_nothing_in() {
        assert!(matches!(off_thread(|| Ok(None)).await, Ok(None)));
        assert!(matches!(off_thread(|| panic!("the check fails")).await, Err(End::Cut)));
    }

    #[test]
    fn a_host_is_read_without_its_interface() {
        let key = |value: &str| host_key(value, "80");
        assert_eq!(key("[FE80::1%en0]:7443").as_deref(), Some("[fe80::1]:7443"));
        assert_eq!(key("[0:0::1%lo]").as_deref(), Some("[::1]:80"));
        assert_eq!((key("[%lo]:1"), key("[127.0.0.1]:1")), (None, None));
    }

    // A client that always has more to say, and counts how often it was read.
    struct Endless(usize);

    impl AsyncRead for Endless {
        fn poll_read(mut self: Pin<&mut Self>, _: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
            self.0 += 1;
            buffer.put_slice(b"x");
            Poll::Ready(Ok(()))
        }
    }

    impl AsyncWrite for Endless {
        fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
            Poll::Ready(Ok(bytes.len()))
        }

        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }

        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn while_places_are_taken_a_flood_is_read_for_16_pieces_only() {
        // This connection has no place itself: with 0 places they are always crowded.
        for (max_connections, crowded) in [(0, true), (64, false)] {
            let world = world();
            let limits = Limits {
                max_connections,
                ..Limits::default()
            };
            let listener = world.start(limits).await;
            let mut connection = Connection {
                stream: Endless(0),
                shared: listener.shared.clone(),
                from: "192.0.2.1".into(),
                parser: Parser::new(),
                buffer: Vec::new(),
            };
            connection.stream.write_all(b"HTTP/1.1 404").await.unwrap();
            connection.stream.flush().await.unwrap();
            connection.hang_up().await;
            let reads = connection.stream.0;
            assert!(if crowded { reads == PIECES } else { reads > PIECES }, "{reads}");
            listener.close().await;
        }
    }
}
