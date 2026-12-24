//! The HTTP transport and its protocol state (`createHttpSession`). Each request is one POST whose answer, a JSON body
//! or an SSE stream, is read for that request's id only, so requests run at the same time. A 2025-11-25 session id is
//! kept, sent and renewed; close ends everything and ends the session with DELETE.

use super::lines::{Lines, message_of};
use super::outcome::{End, HttpError, Outcome};
use super::record::Record;
use super::report::Again;
use super::session::{RequestOptions, Watcher, answer_of, server_answer};
use super::{
    CANCEL_REASON, ConnectError, Hidden, LEGACY_VERSION, MODERN_VERSION, client_info, failure, hidden_now, is_version,
    shown_text, text::clean_line,
};
use crate::activity::{self, OnActivity};
use crate::oauth_http::parse_challenge;
use ksp_base::http::hide::hide_secrets;
use ksp_base::http::{Fetch, FetchRequest, Reply};
use ksp_base::traits::{Boxed, stopped};
use ksp_base::{Object, js};
use ksp_secrets::terminal::spawn_within;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::{OnceCell, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

const ACCEPT: &str = "application/json, text/event-stream";
const NOTE_LIMIT: Duration = Duration::from_millis(2000);
const MAX_ANSWERS: usize = 8;
const HIDDEN_MIN: usize = 8;
const BAD_SESSION: &str = "the MCP server sent a session id that is not visible ASCII";

/// The caller's headers, asked for before every request and never shown; `Err`: nothing is sent.
pub type Headers = Arc<dyn Fn() -> Boxed<'static, Result<Vec<(String, String)>, ()>> + Send + Sync>;
/// Told of a 401 to a request that carried this `Authorization` header: whether to send it once more.
pub type OnUnauthorized = Arc<dyn Fn(Option<String>) -> Boxed<'static, bool> + Send + Sync>;

pub(crate) struct Settings {
    pub url: String,
    pub headers: Headers,
    pub on_unauthorized: Option<OnUnauthorized>,
    pub fetch: Arc<dyn Fetch>,
    pub limit: Duration,
    pub max_message_bytes: usize,
    pub hidden: Hidden,
    pub on_activity: Option<OnActivity>,
}

/// The arguments a tool's schema marks with x-mcp-header: (property, header name or None when it is none).
type Marks = Vec<(String, Option<String>)>;

struct State {
    era: String,
    session_id: Option<String>,
    /// Some while a session is renewed; true once it is done.
    renewing: Option<watch::Receiver<bool>>,
    marks: HashMap<String, Marks>,
    /// The pieces of the Authorization headers sent, hidden in the error texts of the server.
    shown: Vec<String>,
    watchers: Vec<Watcher>,
}

pub(crate) struct Session {
    settings: Settings,
    state: Mutex<State>,
    last_id: AtomicU64,
    answering: AtomicUsize,
    /// True once close was asked: everything under way ends.
    closing: watch::Sender<bool>,
    closed: OnceCell<End>,
}

/// One request as it is sent, perhaps more than once.
struct Entry {
    id: u64,
    method: String,
    params: Value,
    body: String,
    limit_ms: Option<u64>,
    /// The record of the sending under way.
    record: Mutex<Option<Record>>,
}

/// What one sending gave, with the headers that matter to the next step.
struct Sending {
    outcome: Outcome,
    session: Option<String>,
    authorization: Option<String>,
}

/// A request that got a response, or how it got none.
struct Fetched {
    reply: Result<Reply, Outcome>,
    authorization: Option<String>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn set(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    match headers.iter_mut().find(|(known, _)| known == name) {
        Some((_, old)) => value.clone_into(old),
        None => headers.push((name.to_owned(), value.to_owned())),
    }
}

/// The caller's headers as `new Headers` takes them: names in lower case, values without the blanks at their ends, the
/// values of one name joined. None for a value that no header can carry: then nothing is sent.
fn headers_of(given: Vec<(String, String)>) -> Option<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, value) in given {
        let value = value.trim_matches(['\t', '\n', '\r', ' ']);
        if value
            .chars()
            .any(|c| matches!(c, '\0' | '\r' | '\n') || u32::from(c) > 255)
        {
            return None;
        }
        let name = name.to_ascii_lowercase();
        match out.iter_mut().find(|(known, _)| *known == name) {
            Some((_, old)) => *old = format!("{old}, {value}"),
            None => out.push((name, value.to_owned())),
        }
    }
    Some(out)
}

/// `Date.parse` of the forms of an HTTP date, in seconds since 1970; None for anything else.
pub(super) fn http_date(text: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let month_of = |word: &str| {
        let at = MONTHS.iter().position(|month| word.eq_ignore_ascii_case(month))?;
        i64::try_from(at + 1).ok()
    };
    let number = |word: &str| {
        word.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| word.parse::<i64>().ok())
            .flatten()
    };
    let words: Vec<&str> = text.split([' ', '-', ',']).filter(|word| !word.is_empty()).collect();
    let (day, month, year, time, local) = match words.as_slice() {
        // "Tue, 22 Dec 2026 10:00:00 GMT" and "Tuesday, 22-Dec-26 10:00:00 GMT"
        [_, day, month, year, time, "GMT"] => (number(day)?, month_of(month)?, number(year)?, *time, false),
        // "Tue Dec 22 10:00:00 2026", which names no zone: local time.
        [_, month, day, time, year] => (number(day)?, month_of(month)?, number(year)?, *time, true),
        _ => return None,
    };
    let year = match year {
        0..=49 => year + 2000,
        50..=99 => year + 1900,
        other => other,
    };
    let mut clock = time.split(':').map(number);
    let (hour, minute, second) = (clock.next()??, clock.next()??, clock.next()??);
    if !(1..=31).contains(&day)
        || hour > 24
        || (hour == 24 && minute + second > 0)
        || minute > 59
        || second > 59
        || year > 9999
    {
        return None;
    }
    // Days since 1970 of a date of the proleptic Gregorian calendar.
    let shifted = if month > 2 { year } else { year - 1 };
    let era_year = shifted.rem_euclid(400);
    let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let day_of_era = era_year * 365 + era_year / 4 - era_year / 100 + day_of_year;
    let days = shifted.div_euclid(400) * 146_097 + day_of_era - 719_468;
    let seconds = ((days * 24 + hour) * 60 + minute) * 60 + second;
    if local {
        return Some(ksp_base::time::from_local(seconds * 1000).div_euclid(1000));
    }
    Some(seconds)
}

/// The seconds `Retry-After` asks for. No text of the server is kept.
fn retry_after(value: Option<&str>) -> Option<f64> {
    let value = value?;
    if (1..=9).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit()) {
        return value.parse().ok();
    }
    let when = http_date(value)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    let left = (when as f64 * 1000.0 - now.as_millis() as f64) / 1000.0;
    Some(left.ceil().max(0.0))
}

/// A value as a header carries it: a text as it is, a number or a boolean as JSON writes it; None when it cannot be
/// sent as it is (`^(?:[\x21-\x7e](?:[\x20-\x7e]{0,998}[\x21-\x7e])?)?$`).
fn header_text(value: &Value) -> Option<String> {
    let text = match value {
        Value::Number(_) | Value::Bool(_) | Value::String(_) => js::to_text(value),
        _ => return None,
    };
    let fits = text.len() <= 1000
        && text.bytes().all(|b| (b' '..=b'~').contains(&b))
        && !text.starts_with(' ')
        && !text.ends_with(' ');
    fits.then_some(text)
}

fn header_name(value: &Value) -> Option<String> {
    let name = value.as_str()?;
    let fits = (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b));
    fits.then(|| name.to_owned())
}

fn marks_of(tool: &Value) -> Marks {
    let properties = tool
        .get("inputSchema")
        .and_then(|schema| schema.get("properties"))
        .and_then(Value::as_object);
    let marked = properties.into_iter().flatten();
    marked
        .filter_map(|(property, of)| Some((property.clone(), header_name(of.as_object()?.get("x-mcp-header")?))))
        .collect()
}

/// Mcp-Name and an Mcp-Param header for each marked argument given, or why a value cannot be sent. The name of an
/// argument is the server's text: hidden, then clipped.
fn call_headers(
    params: &Value,
    marks: &HashMap<String, Marks>,
    hidden: &[String],
) -> Result<Vec<(String, String)>, String> {
    let refusal = |what: &str, bad_name: bool| {
        let why = if bad_name {
            "but the header name it gives is not 1 to 64 letters, digits, _ or -"
        } else {
            "and its value is not printable ASCII of at most 1000 characters without a space at either end"
        };
        format!("ksproxy cannot send this call: the MCP server wants {what} in a header, {why}")
    };
    let name = params.get("name").unwrap_or(&Value::Null);
    let mut out = vec![(
        "mcp-name".to_owned(),
        header_text(name).ok_or_else(|| refusal("the tool name", false))?,
    )];
    let marked = name.as_str().and_then(|name| marks.get(name));
    for (property, header) in marked.into_iter().flatten() {
        let Some(value) = params["arguments"]
            .as_object()
            .and_then(|arguments| arguments.get(property))
        else {
            continue;
        };
        let what = || format!("the argument {}", shown_text(property, hidden, 64, clean_line));
        let Some(header) = header else {
            return Err(refusal(&what(), true));
        };
        let value = header_text(value).ok_or_else(|| refusal(&what(), false))?;
        set(&mut out, &format!("mcp-param-{}", header.to_ascii_lowercase()), &value);
    }
    Ok(out)
}

/// The most that the answer of a call that was given up waits for its cancel to be sent.
const CANCEL_GRACE: Duration = Duration::from_millis(500);

/// The wait that the closing of the session ends.
async fn closed(mut closing: watch::Receiver<bool>) {
    closing.wait_for(|closing| *closing).await.ok();
}

async fn until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

async fn stop_of(options: &RequestOptions) {
    match &options.stop {
        Some(stop) => stopped(stop.clone()).await,
        None => std::future::pending().await,
    }
}

/// An answer whose end was not read: the server may still be working on it.
fn unanswered(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::TooLarge | Outcome::NotJson | Outcome::CutOff)
}

/// A request whose future is dropped is left as one that was stopped: its line, and the cancel of a call. `entry` is
/// None once the wait has its end.
struct Left<'a> {
    session: &'a Arc<Session>,
    entry: Option<&'a Entry>,
    call: bool,
}

/// The end of a renewal of the session, also by a panic: the next request that needs one starts it.
struct RenewalOver(Arc<Session>, watch::Sender<bool>);

impl Drop for RenewalOver {
    fn drop(&mut self) {
        lock(&self.0.state).renewing = None;
        self.1.send_replace(true);
    }
}

/// One of the `MAX_ANSWERS` places of an answer on its way, given back when it is dropped.
struct AnswerPlace(Arc<Session>);

impl Drop for AnswerPlace {
    fn drop(&mut self) {
        self.0.answering.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Drop for Left<'_> {
    fn drop(&mut self) {
        if let Some(entry) = self.entry {
            // The task sends on its own: a drop waits for nothing.
            drop(self.session.leave(entry, &Outcome::TimedOut, false, self.call));
        }
    }
}

/// What one message is for the request `id`: its answer, or None to read on.
fn take(session: &Arc<Session>, message: &Value, id: u64, bytes: usize) -> Option<Outcome> {
    let object = message.as_object()?;
    if let Some(method) = object.get("method").and_then(Value::as_str) {
        if let Some(asked) = object.get("id").filter(|id| id.is_string() || id.is_number()) {
            session.answer_server(server_answer(asked, method));
        }
        return None;
    }
    if object.get("id").and_then(Value::as_f64) != Some(id as f64) {
        return None;
    }
    Some(match answer_of(object, bytes) {
        Outcome::Rpc { code, message } => Outcome::Rpc {
            code,
            message: session.hide(&message),
        },
        other => other,
    })
}

fn parsed(session: &Arc<Session>, text: &str, id: u64) -> Option<Outcome> {
    match message_of(text) {
        Ok(message) => take(session, &message, id, text.len()),
        Err(_) => Some(Outcome::NotJson),
    }
}

/// An SSE stream: only data lines count, joined by newlines into one message per event. Every line, and the data of
/// every event, is at most the limit of a message. Nothing after the outcome is read.
async fn read_events(session: &Arc<Session>, mut reply: Reply, id: u64) -> Outcome {
    let limit = session.settings.max_message_bytes;
    let mut lines = Lines::new(limit);
    let mut data: Vec<String> = Vec::new();
    let mut size = 0;
    let mut outcome = None;
    loop {
        let chunk = match reply.body.next().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) | Err(_) => return Outcome::CutOff,
        };
        // Both closures may end the reading: the second is told of a line past the limit. The first end counts, so no
        // line after a line past the limit is read.
        let too_long = AtomicBool::new(false);
        let mut on_line = |line: &[u8]| {
            if outcome.is_some() || too_long.load(Ordering::SeqCst) {
                return;
            }
            let text = String::from_utf8_lossy(line);
            let text = text.strip_suffix('\r').unwrap_or(&text);
            if text.is_empty() {
                let joined = data.join("\n");
                data.clear();
                size = 0;
                if !js::trim(&joined).is_empty() {
                    outcome = parsed(session, &joined, id);
                }
            } else if let Some(value) = text.strip_prefix("data:") {
                size += line.len();
                if size > limit {
                    outcome = Some(Outcome::TooLarge);
                } else {
                    data.push(value.strip_prefix(' ').unwrap_or(value).to_owned());
                }
            }
        };
        lines.push(&chunk, &mut on_line, || too_long.store(true, Ordering::SeqCst));
        if let Some(outcome) = outcome.take() {
            return outcome;
        }
        if too_long.load(Ordering::SeqCst) {
            return Outcome::TooLarge;
        }
        // A server that never stops writing leaves the other tasks their turn.
        tokio::task::yield_now().await;
    }
}

/// A JSON body: at most the limit of a message, then one message.
async fn read_body(session: &Arc<Session>, mut reply: Reply, id: u64) -> Outcome {
    let mut body = Vec::new();
    loop {
        match reply.body.next().await {
            Ok(Some(chunk)) if body.len() + chunk.len() > session.settings.max_message_bytes => {
                return Outcome::TooLarge;
            }
            Ok(Some(chunk)) => body.extend_from_slice(&chunk),
            Ok(None) => break,
            Err(_) => return Outcome::CutOff,
        }
        tokio::task::yield_now().await;
    }
    let text = String::from_utf8_lossy(&body);
    if js::trim(&text).is_empty() {
        return Outcome::CutOff;
    }
    parsed(session, &text, id).unwrap_or(Outcome::CutOff)
}

impl Session {
    pub fn new(settings: Settings) -> Arc<Session> {
        let state = State {
            era: MODERN_VERSION.to_owned(),
            session_id: None,
            renewing: None,
            marks: HashMap::new(),
            shown: Vec::new(),
            watchers: Vec::new(),
        };
        Arc::new(Session {
            settings,
            state: Mutex::new(state),
            last_id: AtomicU64::new(0),
            answering: AtomicUsize::new(0),
            closing: watch::Sender::new(false),
            closed: OnceCell::new(),
        })
    }

    /// The texts of the caller and the pieces of the Authorization headers sent, hidden in one pass.
    fn hide(&self, text: &str) -> String {
        let mut values = hidden_now(&self.settings.hidden);
        values.extend(lock(&self.state).shown.iter().cloned());
        hide_secrets(text, &values, true)
    }

    fn remember(&self, authorization: &str) {
        let rest = authorization.split_once(' ').map_or(authorization, |(_, rest)| rest);
        let parts = [authorization, rest, js::trim(rest)]
            .into_iter()
            .chain(authorization.split(' '));
        let shown = &mut lock(&self.state).shown;
        for part in parts.filter(|part| js::len(part) >= HIDDEN_MIN) {
            if !shown.iter().any(|one| one == part) {
                shown.push(part.to_owned());
            }
        }
    }

    fn report(&self, record: Option<Record>, outcome: &Outcome, by_timeout: bool) {
        let report = record.and_then(|record| record.over(outcome, by_timeout));
        if let (Some(on_activity), Some(report)) = (&self.settings.on_activity, report) {
            activity::tell(on_activity, &report);
        }
    }

    fn record(&self, method: &str, params: &Value, again: Option<Again>, limit_ms: Option<u64>) -> Option<Record> {
        self.settings
            .on_activity
            .as_ref()
            .map(|_| Record::new(method, params, again, limit_ms))
    }

    /// ksproxy's headers of a message: initialize asks `LEGACY_VERSION` and carries no session; anything else the era,
    /// the session when there is one, and in the 2026-07-28 era Mcp-Method.
    fn own_headers(&self, method: Option<&str>) -> Vec<(&'static str, String)> {
        let mut out = vec![
            ("accept", ACCEPT.to_owned()),
            ("content-type", "application/json".to_owned()),
        ];
        if method == Some("initialize") {
            out.push(("mcp-protocol-version", LEGACY_VERSION.to_owned()));
            return out;
        }
        let state = lock(&self.state);
        out.push(("mcp-protocol-version", state.era.clone()));
        out.extend(state.session_id.clone().map(|id| ("mcp-session-id", id)));
        if let (MODERN_VERSION, Some(method)) = (state.era.as_str(), method) {
            out.push(("mcp-method", method.to_owned()));
        }
        out
    }

    /// One HTTP request that never follows a redirect. The caller's headers are asked for in a task of their own, so
    /// that a wait that is dropped ends no renewal of a login.
    async fn fetch_once(
        &self,
        method: &str,
        own: Vec<(&str, String)>,
        body: Option<&str>,
        record: Option<&Mutex<Option<Record>>>,
    ) -> Fetched {
        let unmade = |authorization| Fetched {
            reply: Err(Outcome::Unreachable {
                reason: None,
                not_sent: true,
            }),
            authorization,
        };
        let asked = spawn_within((self.settings.headers)());
        let Some(mut headers) = asked.await.ok().and_then(Result::ok).and_then(headers_of) else {
            return unmade(None);
        };
        let authorization = |headers: &[(String, String)]| {
            headers
                .iter()
                .find(|(name, _)| name == "authorization")
                .map(|(_, value)| value.clone())
        };
        if let Some(value) = authorization(&headers) {
            self.remember(&value);
        }
        for (name, value) in own {
            set(&mut headers, name, &value);
        }
        let sent = authorization(&headers);
        if let Some(record) = record
            && let Some(record) = lock(record).as_mut()
        {
            record.at = Instant::now();
        }
        let request = FetchRequest {
            method,
            url: &self.settings.url,
            headers: &headers,
            body: body.map(str::as_bytes),
        };
        let reply = self
            .settings
            .fetch
            .fetch(request)
            .await
            .map_err(|error| Outcome::Unreachable {
                reason: error.reason.map(str::to_owned),
                not_sent: false,
            });
        if let (Ok(reply), Some(record)) = (&reply, record)
            && let Some(record) = lock(record).as_mut()
        {
            record.status = Some(reply.status);
        }
        Fetched {
            reply,
            authorization: sent,
        }
    }

    /// A message ksproxy sends on its own, a notification or an answer: whatever comes back is not read.
    async fn note(&self, message: &Value, limit: Option<Duration>) {
        let own = self.own_headers(message.get("method").and_then(Value::as_str));
        let body = js::stringify(message);
        tokio::select! {
            biased;
            () = closed(self.closing.subscribe()) => {}
            () = until(limit.map(|limit| Instant::now() + limit)) => {}
            _ = self.fetch_once("POST", own, Some(&body), None) => {}
        }
    }

    fn cancel(self: &Arc<Self>, id: u64) -> JoinHandle<()> {
        let params = json!({ "requestId": id, "reason": CANCEL_REASON });
        let cancel = json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": params });
        let session = self.clone();
        spawn_within(async move { session.note(&cancel, Some(NOTE_LIMIT)).await })
    }

    /// A request from the server inside a stream gets its answer, at most `MAX_ANSWERS` on their way at once.
    fn answer_server(self: &Arc<Self>, answer: Value) {
        if self.answering.fetch_add(1, Ordering::SeqCst) >= MAX_ANSWERS {
            self.answering.fetch_sub(1, Ordering::SeqCst);
            return;
        }
        let place = AnswerPlace(self.clone());
        spawn_within(async move {
            place.0.note(&answer, Some(NOTE_LIMIT)).await;
        });
    }

    fn entry(&self, method: &str, params: Value, limit_ms: Option<u64>) -> Entry {
        let id = self.last_id.fetch_add(1, Ordering::SeqCst) + 1;
        let body = js::stringify(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        Entry {
            id,
            method: method.to_owned(),
            params,
            body,
            limit_ms,
            record: Mutex::new(None),
        }
    }

    /// One POST of a request and the reading of its answer; the stream is closed once the outcome is known.
    async fn post(self: &Arc<Self>, entry: &Entry, again: Option<Again>) -> Sending {
        let nothing = |outcome| Sending {
            outcome,
            session: None,
            authorization: None,
        };
        let mut own = self.own_headers(Some(&entry.method));
        let named = {
            let state = lock(&self.state);
            (state.era == MODERN_VERSION && entry.method == "tools/call")
                .then(|| call_headers(&entry.params, &state.marks, &hidden_now(&self.settings.hidden)))
        };
        let named = match named.transpose() {
            Ok(named) => named.unwrap_or_default(),
            Err(message) => {
                return nothing(Outcome::Rpc {
                    code: Some(-32602.0),
                    message,
                });
            }
        };
        for (name, value) in &named {
            own.push((name, value.clone()));
        }
        *lock(&entry.record) = self.record(&entry.method, &entry.params, again, entry.limit_ms);
        let fetched = self
            .fetch_once("POST", own, Some(&entry.body), Some(&entry.record))
            .await;
        let reply = match fetched.reply {
            Ok(reply) => reply,
            Err(missed) => {
                let record = lock(&entry.record).take();
                self.report(record, &missed, false);
                return Sending {
                    outcome: missed,
                    session: None,
                    authorization: fetched.authorization,
                };
            }
        };
        let session = reply.header("mcp-session-id");
        let status = reply.status;
        let outcome = if (200..300).contains(&status) {
            let kind = reply.header("content-type").unwrap_or_default();
            if js::lower(&kind).starts_with("text/event-stream") {
                read_events(self, reply, entry.id).await
            } else {
                read_body(self, reply, entry.id).await
            }
        } else {
            let challenge = matches!(status, 401 | 403)
                .then(|| reply.header("www-authenticate"))
                .flatten()
                .and_then(|header| parse_challenge(&header));
            Outcome::Http(HttpError {
                status: Some(f64::from(status)),
                retry_after: retry_after(reply.header("retry-after").as_deref()),
                challenge,
            })
        };
        let record = lock(&entry.record).take();
        self.report(record, &outcome, false);
        Sending {
            outcome,
            session,
            authorization: fetched.authorization,
        }
    }

    /// A POST, and on a 401 with `on_unauthorized`: once, it may ask for the POST to be sent once more. A resend whose
    /// header could not be made keeps the first 401: the request did go out once, and was refused.
    async fn authorized(self: &Arc<Self>, entry: &Entry, again: Option<Again>) -> Sending {
        let first = self.post(entry, again).await;
        let refused = matches!(&first.outcome, Outcome::Http(error) if error.status == Some(401.0));
        let Some(on_unauthorized) = self.settings.on_unauthorized.as_ref().filter(|_| refused) else {
            return first;
        };
        // A task of its own: a renewal under way is not ended with this request.
        let renewed = spawn_within(on_unauthorized(first.authorization.clone())).await;
        if !renewed.unwrap_or(false) {
            return first;
        }
        let second = self.post(entry, Some(Again::Resend)).await;
        if matches!(second.outcome, Outcome::Unreachable { not_sent: true, .. }) {
            first
        } else {
            second
        }
    }

    /// `initialize` asking `LEGACY_VERSION`, then notifications/initialized. The era is the version answered, the
    /// session the id given, if any.
    async fn initialize_now(
        self: &Arc<Self>,
        entry: &Entry,
        again: Option<Again>,
    ) -> Result<Option<Value>, ConnectError> {
        let init = self.authorized(entry, again).await;
        let Outcome::Result { result, .. } = &init.outcome else {
            let hidden = hidden_now(&self.settings.hidden);
            return Err(failure(
                "initialize",
                &init.outcome,
                self.settings.max_message_bytes,
                &hidden,
            ));
        };
        let version = result
            .get("protocolVersion")
            .and_then(Value::as_str)
            .filter(|v| is_version(v));
        let Some(version) = version else {
            return Err(ConnectError::new(
                "the MCP server answered initialize without a protocol version",
            ));
        };
        if init
            .session
            .as_deref()
            .is_some_and(|id| id.is_empty() || !id.bytes().all(|b| b.is_ascii_graphic()))
        {
            return Err(ConnectError::new(BAD_SESSION));
        }
        {
            let mut state = lock(&self.state);
            version.clone_into(&mut state.era);
            state.session_id = init.session.clone();
        }
        self.note(
            &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            None,
        )
        .await;
        Ok(result.get("serverInfo").cloned())
    }

    /// `initialize_now` within the deadline and the stop: an end of the wait is an error, and the caller says which.
    pub async fn initialize(
        self: &Arc<Self>,
        options: &RequestOptions,
        again: Option<Again>,
    ) -> Result<Option<Value>, ConnectError> {
        let params = json!({ "protocolVersion": LEGACY_VERSION, "capabilities": {}, "clientInfo": client_info() });
        let entry = self.entry("initialize", params, Some(super::millis(self.settings.limit)));
        let by_timeout = tokio::select! {
            biased;
            () = stop_of(options) => false,
            () = until(options.deadline) => true,
            done = self.initialize_now(&entry, again) => return done,
        };
        let record = lock(&entry.record).take();
        self.report(
            record,
            &Outcome::Unreachable {
                reason: None,
                not_sent: false,
            },
            by_timeout,
        );
        Err(ConnectError::new("the wait for initialize was stopped"))
    }

    /// One renewal at a time, shared by every request that met the same old session; none when the session changed
    /// since the request was sent. Its failure is not told: the request is repeated and gets its own answer.
    async fn renew(self: &Arc<Self>, sent: &str) {
        let renewing = {
            let mut state = lock(&self.state);
            if state.renewing.is_none() && state.session_id.as_deref() == Some(sent) {
                let (done, renewing) = watch::channel(false);
                state.renewing = Some(renewing);
                let session = self.clone();
                spawn_within(async move {
                    let options = RequestOptions {
                        deadline: Some(Instant::now() + session.settings.limit),
                        ..RequestOptions::default()
                    };
                    let _over = RenewalOver(session.clone(), done);
                    // A close ends the renewal: nothing more is sent, a resend with a renewed login least of all.
                    tokio::select! {
                        biased;
                        () = closed(session.closing.subscribe()) => {}
                        _ = session.initialize(&options, Some(Again::Renew)) => {}
                    }
                });
            }
            state.renewing.clone()
        };
        if let Some(mut renewing) = renewing {
            renewing.wait_for(|done| *done).await.ok();
        }
    }

    /// A request waits for a renewal under way; a 404 on the session it carried renews it, and the request is sent once
    /// more.
    async fn exchange(self: &Arc<Self>, entry: &Entry) -> Outcome {
        let renewing = lock(&self.state).renewing.clone();
        if let Some(mut renewing) = renewing {
            renewing.wait_for(|done| *done).await.ok();
        }
        let sent = lock(&self.state).session_id.clone();
        let first = self.authorized(entry, None).await.outcome;
        let gone = matches!(&first, Outcome::Http(error) if error.status == Some(404.0));
        let Some(sent) = sent.filter(|_| gone) else {
            return first;
        };
        self.renew(&sent).await;
        self.authorized(entry, Some(Again::Resend)).await.outcome
    }

    pub async fn request(self: &Arc<Self>, method: &str, params: Value, options: RequestOptions) -> Outcome {
        let end = || Outcome::Ended(End::default());
        if *self.closing.borrow() {
            return end();
        }
        if options.stop.as_ref().is_some_and(|stop| *stop.borrow()) {
            return Outcome::TimedOut;
        }
        let entry = self.entry(method, params, options.limit_ms);
        let mut left = Left {
            session: self,
            entry: Some(&entry),
            call: options.call,
        };
        // What ends the wait before the answer: the closing, a stop, the limit.
        let (outcome, by_timeout) = tokio::select! {
            biased;
            () = closed(self.closing.subscribe()) => (end(), false),
            () = stop_of(&options) => (Outcome::TimedOut, false),
            () = until(options.deadline) => (Outcome::TimedOut, true),
            outcome = self.exchange(&entry) => {
                if !unanswered(&outcome) {
                    left.entry = None;
                    return outcome;
                }
                (outcome, false)
            }
        };
        left.entry = None;
        if let Some(cancel) = self.leave(&entry, &outcome, by_timeout, options.call) {
            // Sent before the answer is given, as Node sends it: a close that follows at once would end it. A server that
            // does not answer it holds the answer no longer than this.
            tokio::time::timeout(CANCEL_GRACE, cancel).await.ok();
        }
        outcome
    }

    /// The end of a wait that got no answer that counts: its line, and the cancel of a call, given back as the task
    /// that sends it.
    fn leave(
        self: &Arc<Self>,
        entry: &Entry,
        outcome: &Outcome,
        by_timeout: bool,
        call: bool,
    ) -> Option<JoinHandle<()>> {
        let record = lock(&entry.record).take();
        self.report(record, outcome, by_timeout);
        // The answer will not be read: a call of the older era is cancelled, as closing its stream does not cancel it.
        let older = lock(&self.state).era != MODERN_VERSION;
        // A drop can come as the runtime ends: then nothing is sent.
        let told = call && older && !*self.closing.borrow() && tokio::runtime::Handle::try_current().is_ok();
        told.then(|| self.cancel(entry.id))
    }

    /// The version that initialize answered.
    pub fn era(&self) -> String {
        lock(&self.state).era.clone()
    }

    pub fn learn(&self, tools: &[Value]) {
        let mut state = lock(&self.state);
        state.marks.clear();
        for tool in tools {
            let marks = marks_of(tool);
            if let (Some(name), false) = (tool.get("name").and_then(Value::as_str), marks.is_empty()) {
                state.marks.insert(name.to_owned(), marks);
            }
        }
    }

    pub fn on_end(&self, watcher: Box<dyn FnOnce(&End) + Send>) {
        let mut state = lock(&self.state);
        if *self.closing.borrow() {
            drop(state);
            tokio::spawn(async move { watcher(&End::default()) });
        } else {
            state.watchers.push(watcher);
        }
    }

    /// Ends what is under way and tells the watchers, once.
    pub fn stop_all(&self) {
        let watchers = {
            let mut state = lock(&self.state);
            if self.closing.send_replace(true) {
                return;
            }
            std::mem::take(&mut state.watchers)
        };
        for watcher in watchers {
            watcher(&End::default());
        }
    }

    async fn end_session(&self) {
        let (era, session) = {
            let state = lock(&self.state);
            (state.era.clone(), state.session_id.clone())
        };
        let Some(session) = session else { return };
        let params = Object::new().into();
        let limit = Some(super::millis(NOTE_LIMIT));
        let record = Mutex::new(self.record("DELETE", &params, None, limit));
        let own = vec![("mcp-protocol-version", era), ("mcp-session-id", session)];
        let (outcome, by_timeout) = tokio::select! {
            biased;
            () = tokio::time::sleep(NOTE_LIMIT) => (Outcome::Unreachable { reason: None, not_sent: false }, true),
            fetched = self.fetch_once("DELETE", own, None, Some(&record)) => match fetched.reply {
                Ok(reply) if (200..300).contains(&reply.status) => {
                    (Outcome::Result { result: json!({}), truncated: false, bytes: 0 }, false)
                }
                Ok(reply) => (Outcome::Http(HttpError { status: Some(f64::from(reply.status)), ..HttpError::default() }), false),
                Err(missed) => (missed, false),
            },
        };
        let record = lock(&record).take();
        self.report(record, &outcome, by_timeout);
    }

    /// Every request still waiting ends; the end is told; DELETE ends a session, with a limit.
    pub async fn close(&self) -> End {
        self.stop_all();
        let closed = self.closed.get_or_init(async || {
            self.end_session().await;
            End::default()
        });
        closed.await.clone()
    }
}
