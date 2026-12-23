//! `send` of src/kinds/engines/http.js: one request and its reply, and the addresses of a target.
//!
//! No task is spawned: the connection is driven by the future of `send` itself, so that a `send` that ends or is dropped
//! closes its socket.

mod fetch;
mod watched;

use crate::checks::{InventoryError, check_service_url};
use crate::http::auth::sent_value;
use crate::http::decode::{Body, BodyReader};
use crate::http::hide::hide_secrets;
use crate::http::proxy::{Proxies, Proxy};
use crate::http::reason::reach_reason;
use crate::http::request::{Refusal, Request};
use crate::http::{tcp, tls};
use crate::js::url;
use crate::traits::{Duplex, Performed, Stop, Tunnel, stopped};
use crate::{Env, js};
pub use fetch::{Chunks, Fetch, FetchError, FetchRequest, NodeFetch, Reply, header_of};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::client::conn::http1;
use hyper::header::{HeaderMap, HeaderName, HeaderValue};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use std::future::Future;
use std::io::{self, Cursor};
use std::pin::{Pin, pin};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Notify;
use tokio::time::Instant;
use watched::{Head, Watched};

const REACH_FAILED: &str = "the service could not be reached\n";
const CUT_OFF: &str = "the reply was cut off\n";
const REDIRECT: &str = "the service answered with a redirect, which is not followed\n";
/// The ports that `fetch` refused.
const BAD_PORTS: &[u16] = &[
    1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101, 102, 103, 104, 109, 110,
    111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389, 427, 465, 512, 513, 514, 515, 526, 530, 531, 532,
    540, 548, 554, 556, 563, 587, 601, 636, 989, 990, 993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061,
    6000, 6566, 6665, 6666, 6667, 6668, 6669, 6679, 6697, 10080,
];
const MAX_CODINGS: usize = 5;
const NO_BODY: [u16; 3] = [204, 205, 304];
/// What Node reads of the status text and the names and values of the headers of a reply.
const MAX_HEADER_BYTES: usize = 16 * 1024;
/// As many headers as fit in that: how many of them are read is for `watched`.
const MAX_HEADERS: usize = MAX_HEADER_BYTES;

/// One request of a call or a check. It holds the headers with the credential, so it derives no `Debug`.
pub struct Call<'a> {
    /// The base of the target, as `validate_base_url` gives it.
    pub base_url: &'a str,
    /// The headers of the target, their names in lower case (`auth_header`, `extra_headers`).
    pub headers: &'a [(String, String)],
    pub request: &'a Request,
    pub timeout: Duration,
    /// The most bytes of the decoded body.
    pub max_bytes: usize,
    pub stop: Option<Stop>,
    /// The tunnel of the opened target (`opened.tunnel`), when it has one: `connectOf` of the JavaScript.
    pub tunnel: Option<&'a dyn Tunnel>,
}

/// What `send` gives.
#[derive(Default, Debug)]
pub struct Sent {
    pub performed: Performed,
    /// The fixed reason of a request that got no reply, for the doctor check only: it goes into no answer and no log
    /// of a call.
    pub reason: Option<&'static str>,
}

/// The base of a target: the reviewer's URL check, and it ends in "/" so that a path is added under it.
pub fn validate_base_url(value: &Value, at: &str) -> Result<String, InventoryError> {
    let href = check_service_url(value, at)?;
    Ok(if href.ends_with('/') { href } else { format!("{href}/") })
}

fn leaves_base() -> Refusal {
    Refusal {
        reason: "the path would leave the base URL of the target".into(),
        short: "path leaves base".into(),
    }
}

/// An address of a request, read as `new URL` reads it.
struct Address {
    /// "http:" or "https:".
    protocol: String,
    /// The host; an IPv6 address in brackets.
    hostname: String,
    /// Empty for the default port of the scheme.
    port: String,
    /// The path with the query, as it goes on the wire.
    target: String,
    href: String,
}

impl Address {
    fn of(url: &url::Url) -> Address {
        Address {
            protocol: url.protocol(),
            hostname: url.hostname(),
            port: url.port(),
            target: format!("{}{}", url.pathname(), url.search()),
            href: url.href(),
        }
    }

    fn secure(&self) -> bool {
        self.protocol == "https:"
    }

    fn number(&self) -> u16 {
        self.port.parse().unwrap_or(if self.secure() { 443 } else { 80 })
    }

    /// The host without the brackets of an IPv6 address.
    fn host(&self) -> &str {
        let name = self.hostname.as_str();
        name.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(name)
    }

    /// The value of the header `host`, and what stands behind the scheme of a request to a proxy.
    fn authority(&self) -> String {
        if self.port.is_empty() {
            self.hostname.clone()
        } else {
            format!("{}:{}", self.hostname, self.port)
        }
    }
}

fn url_of(base_url: &str, segments: &[String], query: &[(String, String)]) -> Result<Address, Refusal> {
    let base = url::parse(base_url).ok_or_else(leaves_base)?;
    let joined = format!("{}{}{}", base.origin(), base.pathname(), segments.join("/"));
    let mut url = url::parse(&joined).ok_or_else(leaves_base)?;
    if !query.is_empty() {
        let pairs = query
            .iter()
            .map(|(n, v)| format!("{}={}", js::encode_form(n), js::encode_form(v)));
        let search = pairs.collect::<Vec<_>>().join("&");
        // `hash` is empty also for a "#" with nothing behind it, which the address keeps.
        let fragment = if url.hash().is_empty() && url.href().ends_with('#') {
            "#".into()
        } else {
            url.hash()
        };
        let set = format!("{}{}?{search}{fragment}", url.origin(), url.pathname());
        url = url::parse(&set).ok_or_else(leaves_base)?;
    }
    if url.origin() != base.origin() || !url.pathname().starts_with(&base.pathname()) || !url.hash().is_empty() {
        return Err(leaves_base());
    }
    Ok(Address::of(&url))
}

/// The URL of a request: the origin and path of the base, then the segments, then the query. It keeps the base's origin
/// and starts with its path, or the request is refused.
pub fn build_url(base_url: &str, segments: &[String], query: &[(String, String)]) -> Result<String, Refusal> {
    Ok(url_of(base_url, segments, query)?.href)
}

/// The host and port of a target's URL for a service tunnel, the port of its scheme when it names none; an IPv6 host
/// keeps its brackets. Empty for what is no URL.
pub fn url_address(base_url: &str) -> String {
    let address = url::parse(base_url).map(|url| Address::of(&url));
    address.map_or_else(String::new, |a| format!("{}:{}", a.hostname, a.number()))
}

/// The headers in the order `fetch` sent them: host, connection close, the given ones with accept and the content type,
/// those that `fetch` added unless a given one has the name, and the length. `None` for what Node refuses to send.
fn request_headers(url: &Address, request: &Request, given: &[(String, String)]) -> Option<HeaderMap> {
    fn set(list: &mut Vec<(String, String)>, name: &str, value: &str) {
        match list.iter_mut().find(|(known, _)| known == name) {
            Some((_, old)) => value.clone_into(old),
            None => list.push((name.into(), value.into())),
        }
    }
    let mut own = Vec::new();
    for (name, value) in given {
        set(&mut own, name, value);
    }
    if !own.iter().any(|(name, _)| name == "accept") {
        set(&mut own, "accept", "application/json, */*");
    }
    if request.body.is_some() {
        set(&mut own, "content-type", "application/json");
    }
    let mut list = Vec::new();
    set(&mut list, "host", &url.authority());
    set(&mut list, "connection", "close");
    for (name, value) in &own {
        set(&mut list, name, sent_value(value));
    }
    let encodings = if url.secure() {
        "br, gzip, deflate"
    } else {
        "gzip, deflate"
    };
    for (name, value) in [
        ("accept-language", "*"),
        ("sec-fetch-mode", "cors"),
        ("user-agent", "node"),
        ("accept-encoding", encodings),
    ] {
        if !given.iter().any(|(known, _)| known == name) {
            set(&mut list, name, value);
        }
    }
    match &request.body {
        Some(body) => set(&mut list, "content-length", &body.len().to_string()),
        None if ["POST", "PUT", "PATCH"].contains(&request.method.as_str()) => set(&mut list, "content-length", "0"),
        None => {}
    }
    let mut headers = HeaderMap::new();
    for (name, value) in list {
        // Node writes each character as one byte and refuses one above U+00FF.
        let bytes: Option<Vec<u8>> = value.chars().map(|c| u8::try_from(c).ok()).collect();
        headers.append(
            HeaderName::from_bytes(name.as_bytes()).ok()?,
            HeaderValue::from_bytes(&bytes?).ok()?,
        );
    }
    Some(headers)
}

/// Why a request got no reply: the code Node would give it, when there is one.
struct NoReply(Option<&'static str>);

fn io_failure(error: &io::Error) -> NoReply {
    NoReply(tcp::code_of(error))
}

fn http_failure(error: &hyper::Error) -> NoReply {
    if error.is_incomplete_message() {
        return NoReply(Some("ECONNRESET"));
    }
    let source = std::error::Error::source(error).and_then(|source| source.downcast_ref::<io::Error>());
    NoReply(source.and_then(tcp::code_of))
}

type Connection = http1::Connection<TokioIo<Watched>, Full<Cursor<Vec<u8>>>>;

/// The head of a reply, and its connection while it is not done.
struct Answered {
    response: hyper::Response<Incoming>,
    connection: Option<Pin<Box<Connection>>>,
    head: Head,
}

/// Waits for `work` while the connection, which gives it its data, is driven.
async fn driven<T>(connection: &mut Option<Pin<Box<Connection>>>, work: impl Future<Output = T>) -> T {
    let mut work = pin!(work);
    loop {
        let Some(running) = connection.as_mut() else {
            return work.await;
        };
        tokio::select! {
            biased;
            done = &mut work => return done,
            // An error of the connection is given to the work too.
            _ = running => *connection = None,
        }
    }
}

/// The way of a request.
#[derive(Clone, Copy)]
enum Way<'a> {
    Direct,
    Tunnel(&'a dyn Tunnel),
    Proxy(&'a Proxy),
}

async fn open(host: &str, port: u16) -> Result<Box<dyn Duplex>, NoReply> {
    let socket = tcp::connect_tcp(host, port).await.map_err(|e| io_failure(&e))?;
    Ok(Box::new(socket))
}

async fn secured(stream: Box<dyn Duplex>, host: &str) -> Result<Box<dyn Duplex>, NoReply> {
    tls::connect_http(stream, host).await.map_err(|e| io_failure(&e))
}

/// Asks the proxy for a tunnel to the target (CONNECT). Only a 200 gives one.
async fn tunnelled(mut stream: Box<dyn Duplex>, url: &Address, proxy: &Proxy) -> Result<Box<dyn Duplex>, NoReply> {
    let (name, port) = (&url.hostname, url.number());
    let login = proxy.authorization.as_ref();
    let login = login.map_or_else(String::new, |value| format!("proxy-authorization: {value}\r\n"));
    let ask = format!("CONNECT {name}:{port} HTTP/1.1\r\n{login}host: {name}:{port}\r\n\r\n");
    stream.write_all(ask.as_bytes()).await.map_err(|e| io_failure(&e))?;
    stream.flush().await.map_err(|e| io_failure(&e))?;
    granted(stream).await
}

/// Whether the reply to a CONNECT starts with a status line that Node takes: 200, and then a space or the end of the line.
fn granted_line(head: &[u8]) -> bool {
    let rest = [&b"HTTP/1.1 200"[..], b"HTTP/1.0 200"]
        .into_iter()
        .find_map(|start| head.strip_prefix(start));
    matches!(rest.and_then(<[u8]>::first), Some(b' ' | b'\r' | b'\n'))
}

/// Reads the reply to a CONNECT, byte by byte, so that nothing of what follows is taken. Only a 200 gives a tunnel.
async fn granted(mut stream: Box<dyn Duplex>) -> Result<Box<dyn Duplex>, NoReply> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() >= MAX_HEADER_BYTES {
            return Err(NoReply(None));
        }
        head.push(stream.read_u8().await.map_err(|e| io_failure(&e))?);
    }
    if !granted_line(&head) {
        return Err(NoReply(None));
    }
    Ok(stream)
}

async fn connect(url: &Address, way: Way<'_>) -> Result<Box<dyn Duplex>, NoReply> {
    let (host, secure) = (url.host(), url.secure());
    let stream = match way {
        Way::Direct => open(host, url.number()).await?,
        Way::Tunnel(tunnel) => tunnel.connect().await.map_err(|_| NoReply(None))?,
        Way::Proxy(proxy) => {
            let mut stream = open(&proxy.host, proxy.port).await?;
            if proxy.tls {
                stream = secured(stream, &proxy.host).await?;
            }
            if secure {
                tunnelled(stream, url, proxy).await?
            } else {
                stream
            }
        }
    };
    if secure {
        secured(stream, host).await
    } else {
        Ok(stream)
    }
}

/// Sends the request and waits for the head of the reply.
async fn exchange(url: &Address, request: &Request, mut headers: HeaderMap, way: Way<'_>) -> Result<Answered, NoReply> {
    // A plain request goes to the proxy itself, with the whole address as its target.
    let plain_proxy = match way {
        Way::Proxy(proxy) if !url.secure() => Some(proxy),
        _ => None,
    };
    let target = match plain_proxy {
        Some(proxy) => {
            if let Some(login) = &proxy.authorization {
                let value = HeaderValue::from_str(login).map_err(|_| NoReply(None))?;
                headers.insert("proxy-authorization", value);
            }
            headers.insert("proxy-connection", HeaderValue::from_static("close"));
            format!("{}//{}{}", url.protocol, url.authority(), url.target)
        }
        None => url.target.clone(),
    };
    // A method that is none of these says that it sends no body. Node adds that itself, as the last header and in
    // capitals; POST, PUT and PATCH have it from `request_headers`, as http.js gives it to them.
    let method = request.method.as_str();
    let own = ["GET", "HEAD", "DELETE", "OPTIONS", "TRACE", "POST", "PUT", "PATCH"];
    let capitals = request.body.is_none() && !own.contains(&method);
    if capitals {
        headers.append("content-length", HeaderValue::from_static("0"));
    }
    let head = Head::default();
    let stream = Watched::new(connect(url, way).await?, head.clone(), capitals);
    let (mut sender, connection) = http1::Builder::new()
        .max_headers(MAX_HEADERS)
        .max_buf_size(8 * MAX_HEADER_BYTES)
        .handshake(TokioIo::new(stream))
        .await
        .map_err(|e| http_failure(&e))?;
    let body = request.body.clone().unwrap_or_default().into_bytes();
    let mut message = hyper::Request::new(Full::new(Cursor::new(body)));
    *message.method_mut() = hyper::Method::from_bytes(request.method.as_bytes()).map_err(|_| NoReply(None))?;
    *message.uri_mut() = target.parse().map_err(|_| NoReply(None))?;
    *message.headers_mut() = headers;
    // `fetch` failed on a 100 Continue that nothing asked for.
    let unasked = Arc::new(Notify::new());
    let seen = unasked.clone();
    hyper::ext::on_informational(&mut message, move |early| {
        if early.status() == hyper::StatusCode::CONTINUE {
            seen.notify_one();
        }
    });
    let mut connection = Some(Box::pin(connection));
    let answer = sender.send_request(message);
    let response = driven(&mut connection, async {
        tokio::select! {
            biased;
            () = unasked.notified() => Err(NoReply(None)),
            response = answer => response.map_err(|e| http_failure(&e)),
        }
    })
    .await?;
    let status = response.status().as_u16();
    // What Node counts: the status text, and each name and value.
    let reason = response.extensions().get::<hyper::ext::ReasonPhrase>();
    let reason = reason.map_or_else(
        || response.status().canonical_reason().map_or(0, str::len),
        |reason| reason.as_bytes().len(),
    );
    let names_and_values = response
        .headers()
        .iter()
        .map(|(name, value)| name.as_str().len() + value.len());
    let counted = reason + names_and_values.sum::<usize>();
    // A switch of protocol, or a status below 100, is no usable answer.
    if status < 100 || status == 101 || counted >= MAX_HEADER_BYTES {
        return Err(NoReply(None));
    }
    Ok(Answered {
        response,
        connection,
        head,
    })
}

fn timed_out() -> Sent {
    Sent {
        performed: Performed {
            timed_out: true,
            ..Performed::default()
        },
        reason: None,
    }
}

fn unreachable(code: Option<&str>) -> Sent {
    Sent {
        performed: Performed {
            exit_code: Some(1),
            stderr: REACH_FAILED.into(),
            ..Performed::default()
        },
        reason: code.and_then(reach_reason),
    }
}

/// The proxies of this process, as its environment named them when the first request was sent.
fn proxies_of_the_process() -> &'static Proxies {
    static PROXIES: OnceLock<Proxies> = OnceLock::new();
    PROXIES.get_or_init(|| Proxies::from_env(&Env::from_process()))
}

/// Sends one request and reads the reply. It never follows a redirect. `exit_code` is 0 for a 2xx status and 1 else;
/// stdout is HTTP STATUS, the content type, an empty line and the body as text, cut at `max_bytes`, which counts the
/// decoded bytes. `http_status` is the status of the answer; an answer that never came has none. The error is a path
/// that would leave the base of the target.
pub async fn send(call: Call<'_>) -> Result<Sent, Refusal> {
    send_through(call, proxies_of_the_process()).await
}

async fn send_through(call: Call<'_>, proxies: &Proxies) -> Result<Sent, Refusal> {
    // Without a tunnel, a proxy may show its login in a reply.
    let logins = match call.tunnel {
        None => proxies.login_forms(),
        Some(_) => Vec::new(),
    };
    let shown = |text: String| {
        if logins.is_empty() {
            text
        } else {
            hide_secrets(&text, &logins, true)
        }
    };
    let url = url_of(call.base_url, &call.request.segments, &call.request.query)?;
    let deadline = Instant::now() + call.timeout;
    let stop = call.stop.clone();
    let is_stopped = || stop.as_ref().is_some_and(|stop| *stop.borrow());
    // A stop that came before the start makes no connection, so no ssh child of a tunnel is started for nothing.
    if is_stopped() {
        return Ok(timed_out());
    }
    let mut ended = pin!(async {
        let stop = async {
            match call.stop.clone() {
                Some(stop) => stopped(stop).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = tokio::time::sleep_until(deadline) => {}
            () = stop => {}
        }
    });
    let refused_port = url.port.parse().is_ok_and(|port| BAD_PORTS.contains(&port));
    let headers = request_headers(&url, call.request, call.headers);
    let Some(headers) = headers.filter(|_| !refused_port) else {
        return Ok(unreachable(None));
    };
    let chosen = match call.tunnel {
        Some(_) => Ok(None),
        None => proxies.choose(url.secure(), url.host(), url.number()),
    };
    let Ok(chosen) = chosen else {
        return Ok(unreachable(None));
    };
    let way = match (call.tunnel, &chosen) {
        (Some(tunnel), _) => Way::Tunnel(tunnel),
        (None, Some(proxy)) => Way::Proxy(proxy),
        (None, None) => Way::Direct,
    };
    let reply = tokio::select! {
        biased;
        () = &mut ended => return Ok(timed_out()),
        reply = exchange(&url, call.request, headers, way) => reply,
    };
    let Answered {
        response,
        mut connection,
        head: seen,
    } = match reply {
        Ok(reply) => reply,
        Err(NoReply(code)) => return Ok(unreachable(code)),
    };
    let status = response.status().as_u16();
    let encoding = if call.request.method == "HEAD" || NO_BODY.contains(&status) {
        None
    } else {
        seen.header("content-encoding").filter(|value| !value.is_empty())
    };
    let codings = encoding.map(|value| js::lower(&value)).unwrap_or_default();
    let codings: Vec<&str> = codings.split(',').filter(|_| !codings.is_empty()).collect();
    if codings.len() > MAX_CODINGS {
        return Ok(unreachable(None));
    }
    let kind = seen.header("content-type");
    let kind = kind.map_or_else(|| "(none)".into(), |kind| kind.replace(char::is_control, ""));
    let head = format!("HTTP {status}\ncontent-type: {kind}\n\n");
    let mut performed = Performed {
        exit_code: Some(1),
        http_status: Some(status),
        ..Performed::default()
    };
    if (300..400).contains(&status) {
        performed.stdout = shown(head);
        performed.stderr = REDIRECT.into();
        return Ok(Sent {
            performed,
            reason: None,
        });
    }
    let mut reader = BodyReader::new(&codings, call.max_bytes);
    let halt = || Instant::now() >= deadline || is_stopped();
    let mut incoming = response.into_body();
    let over = loop {
        let frame = tokio::select! {
            biased;
            () = &mut ended => break true,
            frame = driven(&mut connection, incoming.frame()) => frame,
        };
        match frame {
            None => break false,
            Some(Err(_)) => {
                reader.broke();
                break false;
            }
            Some(Ok(frame)) => {
                if let Some(data) = frame.data_ref()
                    && !reader.push(data, &halt)
                {
                    break halt();
                }
            }
        }
    };
    let Body {
        text: body,
        truncated,
        failed,
    } = reader.finish();
    performed.stdout = shown(head + &body);
    if over {
        performed.exit_code = None;
        performed.timed_out = true;
    } else {
        performed.exit_code = Some(i32::from(!(200..300).contains(&status) || failed));
        performed.stderr = if failed { CUT_OFF.into() } else { String::new() };
        performed.own_stderr = true;
        performed.truncated = truncated;
        performed.cut_off = failed;
    }
    Ok(Sent {
        performed,
        reason: None,
    })
}

#[cfg(test)]
mod tests;
