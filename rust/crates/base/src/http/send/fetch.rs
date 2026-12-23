//! `fetch` of Node for its callers in ksproxy (the MCP transport, the logins, the reviewer's model): one request, the
//! status and headers of its reply, and the body piece by piece. A redirect is given as it is. There is no time limit:
//! whoever calls drops the future or the reply, and that closes the connection. No task is spawned.
//!
//! It shares the connection, TLS, the refused ports, the head of a reply and the decoders with `send`, and differs from
//! it as `fetch` differs from `http` of Node: `connection: keep-alive`, the order of the headers, and NO_PROXY read as
//! `fetch` reads it. A plain request goes to a proxy as Node 26 sends it (Node 24 asked for a tunnel).

use super::watched::{Head, Watched};
use super::{
    Address, BAD_PORTS, Connection, MAX_CODINGS, MAX_HEADER_BYTES, MAX_HEADERS, NO_BODY, NoReply, driven, granted,
    http_failure, io_failure, open, proxies_of_the_process, secured,
};
use crate::http::decode::BodyReader;
use crate::http::proxy::{Proxies, Proxy};
use crate::http::reason::reach_reason;
use crate::js;
use crate::js::url;
use crate::traits::{Boxed, Duplex};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::client::conn::http1;
use hyper::header::{HeaderMap, HeaderName, HeaderValue};
use hyper_util::rt::TokioIo;
use std::io::Cursor;
use std::pin::Pin;
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio::sync::Notify;

/// What goes into one call of the decoders, so that what comes out stays small.
const SLICE: usize = 1024;

/// One request. The headers hold the credential, so it derives no `Debug`.
pub struct FetchRequest<'a> {
    pub method: &'a str,
    pub url: &'a str,
    /// The names in lower case, each once.
    pub headers: &'a [(String, String)],
    pub body: Option<&'a [u8]>,
}

/// A request that got no reply, or a body that broke off. `reason`: the fixed text of the code of the error, when it
/// has one; never a text of the error.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FetchError {
    pub reason: Option<&'static str>,
}

/// The body of a reply.
pub trait Chunks: Send {
    /// The next piece, decoded, or `None` at the end. It may be given up and asked again: nothing is lost.
    fn next(&mut self) -> Boxed<'_, Result<Option<Vec<u8>>, FetchError>>;
}

pub struct Reply {
    pub status: u16,
    /// The names in lower case, in the order they came.
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Chunks>,
}

impl Reply {
    /// `headers.get(name)`: the values of a name joined by ", ", or `None`.
    pub fn header(&self, name: &str) -> Option<String> {
        header_of(&self.headers, name)
    }
}

/// `headers.get(name)` of a list of headers with names in lower case.
pub fn header_of(headers: &[(String, String)], name: &str) -> Option<String> {
    let values: Vec<&str> = headers
        .iter()
        .filter(|(n, _)| n == name)
        .map(|(_, value)| value.as_str())
        .collect();
    (!values.is_empty()).then(|| values.join(", "))
}

pub trait Fetch: Send + Sync {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>>;
}

/// The `fetch` of this process: the proxies of its environment.
#[derive(Debug, Clone, Copy, Default)]
pub struct NodeFetch;

impl Fetch for NodeFetch {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        Box::pin(fetch_through(request, proxies_of_the_process()))
    }
}

impl From<NoReply> for FetchError {
    fn from(NoReply(code): NoReply) -> Self {
        FetchError {
            reason: code.and_then(reach_reason),
        }
    }
}

const REFUSED: FetchError = FetchError { reason: None };
/// The code of undici for a connection that gives no reply it can take.
const CLOSED: NoReply = NoReply(Some("ECONNRESET"));

/// The method as `fetch` sends it; `None` for one that it refuses.
fn method_of(method: &str) -> Option<String> {
    let token = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
    let upper = method.to_ascii_uppercase();
    if method.is_empty() || !method.bytes().all(token) || ["CONNECT", "TRACE", "TRACK"].contains(&upper.as_str()) {
        return None;
    }
    let known = ["DELETE", "GET", "HEAD", "OPTIONS", "POST", "PUT"].contains(&upper.as_str());
    Some(if known { upper } else { method.to_owned() })
}

/// The headers in the order of `fetch`; `None` for one that it refuses.
fn headers_of(
    address: &Address,
    method: &str,
    given: &[(String, String)],
    body: Option<&[u8]>,
    login: Option<&str>,
) -> Option<HeaderMap> {
    let mut connection = if method == "HEAD" { "close" } else { "keep-alive" }.to_owned();
    let mut own: Vec<(String, String)> = Vec::new();
    let mut said = None;
    for (name, value) in given {
        let name = name.to_ascii_lowercase();
        let mut value = value.trim_matches(['\t', '\n', '\r', ' ']).to_owned();
        // What `new Headers` refuses, in any header.
        if value.contains(['\0', '\r', '\n']) || value.chars().any(|c| c > '\u{ff}') {
            return None;
        }
        match name.as_str() {
            // Left out, or replaced, whatever else it holds.
            "host" => continue,
            "sec-fetch-mode" => "cors".clone_into(&mut value),
            _ => {}
        }
        // What undici refuses in a header that it is to send.
        let sendable = value.chars().all(|c| c == '\t' || (c >= ' ' && c != '\u{7f}'));
        if !sendable || HeaderName::from_bytes(name.as_bytes()).is_err() {
            return None;
        }
        match name.as_str() {
            "transfer-encoding" | "keep-alive" | "upgrade" | "expect" => return None,
            // A list of words: "close" among them closes, and what is no word is refused.
            "connection" => {
                for word in value.split(',').map(js::trim) {
                    if HeaderName::from_bytes(word.as_bytes()).is_err() {
                        return None;
                    }
                    if word.eq_ignore_ascii_case("close") {
                        "close".clone_into(&mut connection);
                    }
                }
                continue;
            }
            // Not sent, but kept to be held against the body; one that does not start as a number is refused.
            "content-length" => {
                let digits = value.strip_prefix('+').unwrap_or(&value);
                let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
                said = Some(digits.get(..end).and_then(|n| n.parse::<usize>().ok())?);
                continue;
            }
            _ => {}
        }
        match own.iter_mut().find(|(known, _)| *known == name) {
            Some((_, values)) => *values = format!("{values}, {value}"),
            None => own.push((name, value)),
        }
    }
    let encodings = if address.secure() {
        "br, gzip, deflate"
    } else {
        "gzip, deflate"
    };
    let mut list = vec![
        ("host".to_owned(), address.authority()),
        ("connection".to_owned(), connection),
    ];
    let has = |name: &str| own.iter().any(|(known, _)| known == name);
    let defaults = [
        ("accept", "*/*"),
        ("accept-language", "*"),
        ("sec-fetch-mode", "cors"),
        ("user-agent", "node"),
        ("accept-encoding", encodings),
    ];
    let added: Vec<_> = defaults.into_iter().filter(|(name, _)| !has(name)).collect();
    // The login of a proxy that gets the request itself.
    list.extend(login.map(|login| ("proxy-authorization".to_owned(), login.to_owned())));
    list.extend(own);
    list.extend(added.into_iter().map(|(n, v)| (n.to_owned(), v.to_owned())));
    // An empty body is said to have no length only for a method that is expected to have one.
    let expected = ["POST", "PUT", "PATCH", "PROPFIND", "PROPPATCH", "QUERY"].contains(&method);
    let length = body.map_or(0, <[u8]>::len);
    // A length of the caller that is not that of a body to be sent fails.
    if body.is_some() && said.is_some_and(|said| said != length) {
        return None;
    }
    if length > 0 || expected {
        list.push(("content-length".into(), length.to_string()));
    }
    let mut headers = HeaderMap::new();
    for (name, value) in list {
        let bytes: Option<Vec<u8>> = value.chars().map(|c| u8::try_from(c).ok()).collect();
        headers.append(
            HeaderName::from_bytes(name.as_bytes()).ok()?,
            HeaderValue::from_bytes(&bytes?).ok()?,
        );
    }
    Some(headers)
}

/// Asks the proxy for a tunnel, with the request that `fetch` sends for one.
async fn tunnel(mut stream: Box<dyn Duplex>, address: &Address, proxy: &Proxy) -> Result<Box<dyn Duplex>, NoReply> {
    let login = proxy.authorization.as_ref();
    let login = login.map_or_else(String::new, |value| format!("proxy-authorization: {value}\r\n"));
    let ask = format!(
        "CONNECT {}:{} HTTP/1.1\r\nhost: {}\r\nconnection: close\r\n{login}proxy-connection: keep-alive\r\n\r\n",
        address.hostname,
        address.number(),
        address.authority(),
    );
    stream.write_all(ask.as_bytes()).await.map_err(|e| io_failure(&e))?;
    stream.flush().await.map_err(|e| io_failure(&e))?;
    granted(stream).await
}

/// A plain request goes to a proxy itself, an https one through a tunnel of it.
async fn connect(address: &Address, proxy: Option<&Proxy>) -> Result<Box<dyn Duplex>, NoReply> {
    let stream = match proxy {
        None => open(address.host(), address.number()).await?,
        Some(proxy) => {
            let mut stream = open(&proxy.host, proxy.port).await?;
            if proxy.tls {
                stream = secured(stream, &proxy.host).await?;
            }
            if address.secure() {
                tunnel(stream, address, proxy).await?
            } else {
                stream
            }
        }
    };
    if address.secure() {
        secured(stream, address.host()).await
    } else {
        Ok(stream)
    }
}

/// What is left of a reply: its stream, and the connection that feeds it.
struct Body {
    incoming: Option<Incoming>,
    connection: Option<Pin<Box<Connection>>>,
    /// The decoders; none for a body that is given as it came.
    reader: Option<BodyReader>,
    /// What came and is not decoded yet, and how far it is.
    held: Vec<u8>,
    taken: usize,
    /// The body was not whole: said after its last text.
    cut: bool,
}

impl Body {
    fn end(&mut self) {
        (self.incoming, self.connection, self.reader) = (None, None, None);
        self.held = Vec::new();
    }

    async fn piece(&mut self) -> Result<Option<Vec<u8>>, FetchError> {
        loop {
            if let Some(slice) = self.held.get(self.taken..).filter(|rest| !rest.is_empty()) {
                let slice = slice.get(..SLICE).unwrap_or(slice);
                self.taken += slice.len();
                let out = self.reader.as_mut().and_then(|reader| reader.piece(slice));
                match out {
                    Some(out) if out.is_empty() => continue,
                    Some(out) => return Ok(Some(out)),
                    None => {
                        self.end();
                        return Err(REFUSED);
                    }
                }
            }
            let Some(incoming) = self.incoming.as_mut() else {
                return if std::mem::take(&mut self.cut) {
                    Err(REFUSED)
                } else {
                    Ok(None)
                };
            };
            match driven(&mut self.connection, incoming.frame()).await {
                Some(Ok(frame)) => {
                    let Ok(data) = frame.into_data() else { continue };
                    if self.reader.is_some() {
                        (self.held, self.taken) = (data.to_vec(), 0);
                    } else if !data.is_empty() {
                        return Ok(Some(data.to_vec()));
                    }
                }
                Some(Err(error)) => {
                    self.end();
                    // A stream that stops is a closed connection to undici.
                    let reply = if error.is_parse() { NoReply(None) } else { CLOSED };
                    return Err(reply.into());
                }
                None => {
                    let last = self.reader.as_mut().map(BodyReader::last_piece);
                    self.end();
                    if let Some((out, whole)) = last {
                        self.cut = !whole;
                        if !out.is_empty() {
                            return Ok(Some(out));
                        }
                    }
                }
            }
        }
    }
}

impl Chunks for Body {
    fn next(&mut self) -> Boxed<'_, Result<Option<Vec<u8>>, FetchError>> {
        Box::pin(self.piece())
    }
}

pub(super) async fn fetch_through(request: FetchRequest<'_>, proxies: &Proxies) -> Result<Reply, FetchError> {
    let method = method_of(request.method).ok_or(REFUSED)?;
    let read = url::parse(request.url).ok_or(REFUSED)?;
    let address = Address::of(&read);
    let web = ["http:", "https:"].contains(&address.protocol.as_str());
    if !web || !read.username().is_empty() || !read.password().is_empty() {
        return Err(REFUSED);
    }
    if address.port.parse().is_ok_and(|port| BAD_PORTS.contains(&port)) {
        return Err(REFUSED);
    }
    if request.body.is_some() && (method == "GET" || method == "HEAD") {
        return Err(REFUSED);
    }
    let proxy = proxies
        .choose_for_fetch(address.secure(), &address.hostname, address.number())
        .map_err(|reason| FetchError { reason })?;
    let own_login = |(name, _): &(String, String)| name.eq_ignore_ascii_case("proxy-authorization");
    if proxy.is_some() && request.headers.iter().any(own_login) {
        return Err(REFUSED);
    }
    let plain = proxy.as_ref().filter(|_| !address.secure());
    let login = plain.and_then(|proxy| proxy.authorization.as_deref());
    let headers = headers_of(&address, &method, request.headers, request.body, login).ok_or(REFUSED)?;

    let head = Head::default();
    let stream = Watched::new(connect(&address, proxy.as_ref()).await?, head.clone(), false);
    let (mut sender, connection) = http1::Builder::new()
        .max_headers(MAX_HEADERS)
        .max_buf_size(8 * MAX_HEADER_BYTES)
        .handshake(TokioIo::new(stream))
        .await
        .map_err(|e| http_failure(&e))?;
    let body = request.body.unwrap_or_default().to_vec();
    let mut message = hyper::Request::new(Full::new(Cursor::new(body)));
    *message.method_mut() = hyper::Method::from_bytes(method.as_bytes()).map_err(|_| REFUSED)?;
    // `fetch` keeps a "?" with nothing behind it, which `http` of Node drops.
    let bare = address.href.split('#').next().is_some_and(|href| href.ends_with('?'));
    let mut target = address.target.clone();
    if bare {
        target.push('?');
    }
    if plain.is_some() {
        target = format!("{}//{}{target}", address.protocol, address.authority());
    }
    *message.uri_mut() = target.parse().map_err(|_| REFUSED)?;
    *message.headers_mut() = headers;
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
            () = unasked.notified() => Err(CLOSED),
            response = answer => response.map_err(|e| http_failure(&e)),
        }
    })
    .await?;
    let status = response.status().as_u16();
    if status == 101 {
        return Err(CLOSED.into());
    }
    // undici counts the names and values, not the status text. A 407 is a failure to `fetch`.
    let counted: usize = response
        .headers()
        .iter()
        .map(|(name, value)| name.as_str().len() + value.len())
        .sum();
    if status < 100 || status == 407 || counted >= MAX_HEADER_BYTES {
        return Err(REFUSED);
    }
    let headers = head.headers();
    let encoding = if method == "HEAD" || NO_BODY.contains(&status) {
        None
    } else {
        header_of(&headers, "content-encoding").filter(|value| !value.is_empty())
    };
    let encoding = encoding.map(|value| js::lower(&value));
    let codings: Vec<&str> = encoding.as_deref().map(|e| e.split(',').collect()).unwrap_or_default();
    if codings.len() > MAX_CODINGS {
        return Err(REFUSED);
    }
    let reader = (!codings.is_empty()).then(|| BodyReader::streaming(&codings));
    let mut body = Body {
        incoming: Some(response.into_body()),
        connection,
        reader,
        held: Vec::new(),
        taken: 0,
        cut: false,
    };
    // Node gives a 205 no body, whatever it says of one.
    if status == 205 {
        body.end();
    }
    Ok(Reply {
        status,
        headers,
        body: Box::new(body),
    })
}

#[cfg(test)]
mod tests;
