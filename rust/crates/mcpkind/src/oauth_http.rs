//! src/kinds/mcp/oauth-http.js: what the browser login and the engine share of HTTP.

use crate::params::{decode_component, search_params};
use ksp_base::http::{Fetch, FetchError, FetchRequest, header_of};
use ksp_base::traits::{Stop, stopped};
use ksp_base::{Object, js};
use serde_json::Value;
use std::time::Duration;

pub const NOT_HTTP: &str = "an address of the login is not an http or https address";
pub const UNUSABLE: &str = "a server of the login gave an answer that cannot be used";
/// The length from which a hidden text is matched anywhere in a text of the login; a shorter one only as a whole piece,
/// so that a short secret does not end every login by matching an ordinary word of its addresses.
pub const MIN_HIDDEN: usize = 8;

pub const LOGIN_REQUEST: Duration = Duration::from_millis(30_000);
pub const MAX_LOGIN_ANSWER_BYTES: usize = 1_048_576;
const REDIRECT: &str = "a server of the login answered with a redirect, which is not followed";
const UNREACHABLE: &str = "a server of the login could not be reached";

/// How one request of the login is made. No request follows a redirect; the limit covers the whole answer.
pub struct AskOptions<'a> {
    pub method: &'a str,
    /// Sent as a form.
    pub form: Option<Vec<(String, String)>>,
    /// Sent as JSON.
    pub json: Option<Value>,
    pub headers: &'a [(String, String)],
    pub fetch: &'a dyn Fetch,
    pub stop: Option<Stop>,
    pub limit: Duration,
}

impl<'a> AskOptions<'a> {
    pub fn new(fetch: &'a dyn Fetch) -> Self {
        AskOptions {
            method: "GET",
            form: None,
            json: None,
            headers: &[],
            fetch,
            stop: None,
            limit: LOGIN_REQUEST,
        }
    }
}

/// A redirect, or a server out of reach: a fixed text, and the fixed reason of the error when it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskError {
    pub error: &'static str,
    pub reason: Option<&'static str>,
}

impl From<&'static str> for AskError {
    fn from(error: &'static str) -> AskError {
        AskError { error, reason: None }
    }
}

/// An answer: `body` is its JSON object, or None where it is not JSON, not an object or too large. The body and the
/// headers of an answer of the token address hold tokens, so it has no `Debug`.
pub struct Answer {
    pub status: u16,
    pub body: Option<Object>,
    pub headers: Vec<(String, String)>,
}

impl Answer {
    pub fn header(&self, name: &str) -> Option<String> {
        header_of(&self.headers, name)
    }
}

fn set_header(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    match headers.iter_mut().find(|(known, _)| known.eq_ignore_ascii_case(name)) {
        Some((_, old)) => value.clone_into(old),
        None => headers.push((name.to_ascii_lowercase(), value.to_owned())),
    }
}

/// The reply and its body up to the limit; None for a body that is too large.
async fn exchange(
    url: &str,
    method: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    fetch: &dyn Fetch,
) -> Result<Result<Answer, AskError>, FetchError> {
    let mut reply = fetch
        .fetch(FetchRequest {
            method,
            url,
            headers,
            body,
        })
        .await?;
    if (300..400).contains(&reply.status) {
        return Ok(Err(REDIRECT.into()));
    }
    let mut text = Some(Vec::new());
    while let Some(chunk) = reply.body.next().await? {
        match &mut text {
            Some(read) if read.len() + chunk.len() <= MAX_LOGIN_ANSWER_BYTES => read.extend_from_slice(&chunk),
            _ => {
                text = None;
                break;
            }
        }
    }
    let text = text.map(|read| String::from_utf8_lossy(&read).into_owned());
    let value = text.and_then(|text| js::parse(&text).or_else(|_| js::parse_lossy(&text)).ok());
    let body = match value {
        Some(Value::Object(object)) => Some(object),
        _ => None,
    };
    Ok(Ok(Answer {
        status: reply.status,
        body,
        headers: reply.headers,
    }))
}

/// One request of the login.
pub async fn ask_json(url: &str, options: AskOptions<'_>) -> Result<Answer, AskError> {
    let AskOptions {
        method,
        form,
        json,
        headers: given,
        fetch,
        stop,
        limit,
    } = options;
    let mut headers = vec![("accept".to_owned(), "application/json".to_owned())];
    for (name, value) in given {
        set_header(&mut headers, name, value);
    }
    let body = if let Some(form) = form {
        set_header(&mut headers, "content-type", "application/x-www-form-urlencoded");
        let pairs = form
            .iter()
            .map(|(n, v)| format!("{}={}", js::encode_form(n), js::encode_form(v)));
        Some(pairs.collect::<Vec<_>>().join("&"))
    } else {
        json.map(|json| {
            set_header(&mut headers, "content-type", "application/json");
            js::stringify(&json)
        })
    };
    let ended = async {
        match stop {
            Some(stop) => stopped(stop).await,
            None => std::future::pending().await,
        }
    };
    let out_of_reach = |reason| AskError {
        error: UNREACHABLE,
        reason,
    };
    tokio::select! {
        biased;
        () = ended => Err(out_of_reach(None)),
        () = tokio::time::sleep(limit) => Err(out_of_reach(None)),
        answer = exchange(url, method, &headers, body.as_deref().map(str::as_bytes), fetch) => {
            answer.unwrap_or_else(|error| Err(out_of_reach(error.reason)))
        }
    }
}

/// What the `WWW-Authenticate` of a refused request asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Challenge {
    pub error: Option<String>,
    pub scope: Option<String>,
    pub resource_metadata: Option<String>,
}

/// `SCOPE_RE` (RFC 6749): printable ASCII but the space, the double quote and the backslash, 1 to 128 characters.
pub fn is_scope_name(name: &str) -> bool {
    (1..=128).contains(&name.len()) && name.bytes().all(|b| matches!(b, 0x21 | 0x23..=0x5b | 0x5d..=0x7e))
}

fn decoded(text: &str) -> String {
    decode_component(text).unwrap_or_else(|| text.to_owned())
}

fn decoded_piece(piece: &str) -> String {
    decoded(&piece.replace('+', " "))
}

/// The host and the port of an address as it is written, before a URL parser puts the host in small letters and decodes
/// it (`AUTHORITY`).
fn authority(text: &str) -> (&str, &str) {
    let scheme = |c: char| c.is_ascii_alphanumeric() || "+.-".contains(c);
    let rest = text
        .split_once("://")
        .filter(|(name, _)| name.starts_with(|c: char| c.is_ascii_alphabetic()) && name.chars().all(scheme));
    let Some((_, mut rest)) = rest else { return ("", "") };
    if let Some(at) = rest.find(['/', '?', '#', '@'])
        && rest.get(at..).is_some_and(|after| after.starts_with('@'))
    {
        rest = rest.get(at + 1..).unwrap_or_default();
    }
    let bracketed = rest.starts_with('[').then(|| rest.find([']', '/', '?', '#'])).flatten();
    let end = match bracketed.filter(|at| rest.get(*at..).is_some_and(|after| after.starts_with(']'))) {
        Some(at) => at + 1,
        None => rest.find([':', '/', '?', '#']).unwrap_or(rest.len()),
    };
    let (host, after) = (rest.get(..end).unwrap_or_default(), rest.get(end..).unwrap_or_default());
    let port = after
        .strip_prefix(':')
        .map(|port| port.split(['/', '?', '#']).next().unwrap_or_default());
    (host, port.unwrap_or_default())
}

/// The whole pieces of a text of the login: the text, and for an address each part of its path, each name and value of
/// its query and its port, each as written and decoded; each label of its host; its host.
struct Pieces {
    pieces: Vec<String>,
    labels: Vec<String>,
    hosts: Vec<String>,
}

fn address_pieces(text: &str) -> Pieces {
    let Some(url) = js::url::parse(text) else {
        return Pieces {
            pieces: vec![text.to_owned()],
            labels: Vec::new(),
            hosts: Vec::new(),
        };
    };
    let (host, port) = authority(text);
    let (path, search, url_port) = (url.pathname(), url.search(), url.port());
    let query = search.strip_prefix('?').unwrap_or(&search);
    let raw: Vec<&str> = path
        .split('/')
        .chain(query.split(['&', '=']))
        .chain([url_port.as_str(), port])
        .collect();
    let hosts: Vec<String> = [url.hostname(), host.to_owned(), decoded(host)]
        .iter()
        .map(|h| js::lower(h))
        .collect();
    let mut pieces = vec![text.to_owned()];
    pieces.extend(raw.iter().map(|&piece| piece.to_owned()));
    pieces.extend(raw.iter().map(|piece| decoded_piece(piece)));
    pieces.extend(
        search_params(&search)
            .into_iter()
            .flat_map(|(name, value)| [name, value]),
    );
    let labels = hosts
        .iter()
        .flat_map(|host| host.split('.').map(str::to_owned))
        .collect();
    Pieces { pieces, labels, hosts }
}

/// A short hidden text in a text of the login: one that holds a separator anywhere, as written and decoded, or in its
/// host in any letter case; another as a whole piece, or as a whole host label in any letter case.
fn holds_short(text: &str, value: &str, found: &Pieces) -> bool {
    let lower = js::lower(value);
    if value.contains(['.', '/', '=', '&', '?', ':']) {
        return [text.to_owned(), decoded(text), decoded_piece(text)]
            .iter()
            .any(|each| each.contains(value))
            || found.hosts.iter().any(|host| host.contains(&lower));
    }
    found.pieces.iter().any(|piece| piece == value) || found.labels.contains(&lower)
}

/// Whether a text of the servers of the login holds a hidden text.
pub fn holds_hidden(text: &str, hidden: &[String]) -> bool {
    let found = address_pieces(text);
    hidden.iter().any(|value| {
        if value.chars().count() >= MIN_HIDDEN {
            text.contains(value.as_str())
        } else {
            holds_short(text, value, &found)
        }
    })
}

/// None for an absolute http or https address of printable ASCII only, without a user name, a password or a fragment;
/// else the text that says it is not one. The text is checked as it is written.
pub fn login_url_problem(text: &Value) -> Option<&'static str> {
    let printable = |text: &&str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_graphic());
    let url = text.as_str().filter(printable).and_then(js::url::parse);
    let fits = url.is_some_and(|url| {
        matches!(url.protocol().as_str(), "https:" | "http:")
            && url.username().is_empty()
            && url.password().is_empty()
            && !url.href().contains('#')
    });
    (!fits).then_some(NOT_HTTP)
}

/// The host names of the addresses that are plain http to a host that is not this machine, each once and in order.
pub fn plain_login_hosts(addresses: &[Value], local_hosts: &[String]) -> Vec<String> {
    let mut hosts: Vec<String> = Vec::new();
    for address in addresses {
        let Some(url) = js::url::parse(&js::to_text(address)) else {
            continue;
        };
        let host = url.hostname();
        if url.protocol() == "http:" && !local_hosts.contains(&host) && !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    hosts
}

/// The resource of a target's url: the url without its query and fragment. Empty for what is no URL.
pub fn resource_of(url: &str) -> String {
    let href = js::url::parse(url).map_or_else(String::new, |url| url.href());
    // In a URL as it is written out, "?" and "#" only begin the query and the fragment.
    href.split(['?', '#']).next().unwrap_or_default().to_owned()
}

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "!#$%&'*+.^_`|~-".contains(c)
}

fn blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// What follows a token at the start of a text, with the token.
fn token(text: &str) -> Option<(&str, &str)> {
    let end = text.find(|c| !token_char(c)).unwrap_or(text.len());
    (end > 0).then(|| (text.get(..end).unwrap_or_default(), text.get(end..).unwrap_or_default()))
}

/// The end of a quoted text after its first quote: the value with each `\x` as x, and what follows.
fn quoted(text: &str) -> Option<(String, &str)> {
    let mut value = String::new();
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return Some((value, text.get(at + 1..).unwrap_or_default())),
            '\\' => {
                let (_, next) = chars.next()?;
                if matches!(next, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
                    return None;
                }
                value.push(next);
            }
            other => value.push(other),
        }
    }
    None
}

/// One parameter, a name, "=" and a quoted text or a token: the name, the value or None for an unclosed quote, and what
/// follows.
fn parameter(text: &str) -> Option<(&str, Option<String>, &str)> {
    let (name, rest) = token(text)?;
    let rest = rest
        .trim_start_matches(blank)
        .strip_prefix('=')?
        .trim_start_matches(blank);
    if let Some(inside) = rest.strip_prefix('"') {
        return match quoted(inside) {
            Some((value, after)) => Some((name, Some(value), after)),
            None => Some((name, None, rest)),
        };
    }
    let (value, after) = token(rest).unwrap_or(("", rest));
    // A quote right after a value that is not quoted ends the reading too.
    Some((name, (!after.starts_with('"')).then(|| value.to_owned()), after))
}

/// A scheme, with the token68 after it when there is one.
fn scheme(text: &str) -> Option<(&str, &str)> {
    let (name, rest) = token(text)?;
    let spaced = rest.trim_start_matches(blank);
    let token68 = |c: char| c.is_ascii_alphanumeric() || "._~+/-".contains(c);
    let after = spaced.trim_start_matches(token68);
    if spaced.len() < rest.len() && after.len() < spaced.len() {
        let after = after.trim_start_matches('=');
        let next = after.trim_start_matches(blank);
        if next.is_empty() || next.starts_with(',') {
            return Some((name, after));
        }
    }
    Some((name, rest))
}

/// The parameters of the first Bearer challenge of a `WWW-Authenticate` header, which may hold several; None when there
/// is no Bearer challenge. A parameter given twice keeps its first value. A quote that is never closed ends the reading.
pub fn parse_challenge(value: &str) -> Option<Challenge> {
    let separators =
        |text: &'_ str| -> usize { text.len() - text.trim_start_matches(|c| c == ',' || js::is_space(c)).len() };
    let mut found: Option<Challenge> = None;
    let mut rest = value.get(separators(value)..).unwrap_or_default();
    while !rest.is_empty() {
        if let Some((name, given, after)) = parameter(rest) {
            let Some(given) = given else { break };
            if let Some(found) = &mut found {
                let field = match js::lower(name).as_str() {
                    "error" => Some(&mut found.error),
                    "scope" => Some(&mut found.scope),
                    "resource_metadata" => Some(&mut found.resource_metadata),
                    _ => None,
                };
                if let Some(field) = field {
                    field.get_or_insert(given);
                }
            }
            rest = after;
        } else if let Some((name, after)) = scheme(rest) {
            if found.is_some() {
                break;
            }
            if js::lower(name) == "bearer" {
                found = Some(Challenge::default());
            }
            rest = after;
        } else {
            rest = rest.get(rest.find(',').unwrap_or(rest.len())..).unwrap_or_default();
        }
        rest = rest.get(separators(rest)..).unwrap_or_default();
    }
    found
}

#[cfg(test)]
mod tests;
