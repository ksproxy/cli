//! The requests of one transport of JSON lines (`createSession`): their ids, one call at a time, the answers to the
//! server's requests, and what comes back to whom. A ping does not queue.

use super::outcome::{End, Outcome};
use super::report::{Again, Report, ReportKind};
use super::{CANCEL_REASON, NO_RESULT, NOT_SUPPORTED};
use crate::activity::OnActivity;
use ksp_base::traits::{Stop, stopped};
use ksp_base::{Object, js};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::Instant;

/// While more than this waits to be written to a local server, an answer to its requests is dropped.
const ANSWER_BACKLOG: usize = 1024 * 1024;

/// How one request is waited for.
#[derive(Default)]
pub(crate) struct RequestOptions {
    /// The time limit ends here.
    pub deadline: Option<Instant>,
    /// What the report says the limit was.
    pub limit_ms: Option<u64>,
    pub stop: Option<Stop>,
    /// A tools/call: the server is told when nobody waits for it any more.
    pub call: bool,
    /// Sent at once, without waiting its turn.
    pub unqueued: bool,
}

/// What goes to the writer of the transport.
pub(crate) enum Write {
    Line(String),
    /// No more: stdin is closed.
    Close,
}

struct Record {
    step: String,
    tool: Option<String>,
    limit_ms: Option<u64>,
    at: Instant,
}

struct Entry {
    answer: oneshot::Sender<Outcome>,
    call: bool,
    /// The line, while it waits its turn.
    waiting: Option<String>,
    record: Option<Record>,
}

type Watcher = Box<dyn FnOnce(&End) + Send>;

#[derive(Default)]
struct State {
    entries: HashMap<u64, Entry>,
    queue: VecDeque<u64>,
    current: Option<u64>,
    last_id: u64,
    ended: Option<End>,
    watchers: Vec<Watcher>,
}

pub(crate) struct Session {
    state: Mutex<State>,
    out: mpsc::UnboundedSender<Write>,
    /// The bytes given to the writer and not written yet.
    pub backlog: AtomicUsize,
    /// Told when the first line is given to the writer: before it, no line of the server is read.
    pub started: Notify,
    report: Option<OnActivity>,
}

/// Takes the place of a request back when its wait is dropped half way.
struct Guard<'a> {
    session: &'a Session,
    id: u64,
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        self.session.abandon(self.id, Outcome::TimedOut, false);
    }
}

async fn at(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

async fn stop_of(stop: Option<Stop>) {
    match stop {
        Some(stop) => stopped(stop).await,
        None => std::future::pending().await,
    }
}

/// The report of a request that is over.
fn report_of(record: Record, outcome: &Outcome, by_timeout: bool) -> Report {
    let kind = match outcome {
        Outcome::Result { result, .. } => match result.get("tools").and_then(Value::as_array) {
            Some(tools) if record.step == "tools/list" => ReportKind::Tools(tools.len()),
            _ => ReportKind::Answered,
        },
        Outcome::Rpc { code, .. } => ReportKind::Rpc(*code),
        Outcome::Http(_) => ReportKind::Http,
        Outcome::TimedOut | Outcome::Unreachable { .. } if by_timeout && record.limit_ms.is_some() => {
            ReportKind::Timeout(record.limit_ms.unwrap_or_default())
        }
        Outcome::TooLarge => ReportKind::TooLarge,
        Outcome::NotJson => ReportKind::NotJson,
        Outcome::CutOff => ReportKind::CutOff,
        Outcome::Unreachable { reason } => ReportKind::Unreachable(reason.clone()),
        _ => ReportKind::None,
    };
    Report {
        step: record.step,
        tool: record.tool,
        again: None::<Again>,
        status: None,
        ms: u64::try_from(record.at.elapsed().as_millis()).unwrap_or(u64::MAX),
        outcome: kind,
    }
}

/// The outcome of an answer: an error object wins, then a result object; anything else is an error of its own.
fn answer_of(message: &Object, bytes: usize) -> Outcome {
    if let Some(error) = message.get("error").and_then(Value::as_object) {
        let code = error
            .get("code")
            .and_then(Value::as_f64)
            .filter(|code| code.fract() == 0.0);
        let text = error.get("message").and_then(Value::as_str).unwrap_or_default();
        return Outcome::Rpc {
            code,
            message: text.to_owned(),
        };
    }
    match message.get("result") {
        Some(result @ Value::Object(_)) => Outcome::Result {
            result: result.clone(),
            truncated: false,
            bytes,
        },
        _ => Outcome::Rpc {
            code: Some(-32603.0),
            message: NO_RESULT.to_owned(),
        },
    }
}

/// The answer to a request from the server: ping gets an empty result, anything else is refused.
fn server_answer(id: &Value, method: &str) -> Value {
    if method == "ping" {
        return json!({ "jsonrpc": "2.0", "id": id, "result": {} });
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": NOT_SUPPORTED } })
}

impl Session {
    pub fn new(out: mpsc::UnboundedSender<Write>, report: Option<OnActivity>) -> Arc<Session> {
        Arc::new(Session {
            state: Mutex::default(),
            out,
            backlog: AtomicUsize::new(0),
            started: Notify::new(),
            report,
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, line: String) {
        self.backlog.fetch_add(line.len() + 1, Ordering::SeqCst);
        // A writer that is gone has nothing left to write to.
        self.out.send(Write::Line(line)).ok();
        self.started.notify_one();
    }

    /// Closes the server's stdin, once what waits is written.
    pub fn close_input(&self) {
        self.out.send(Write::Close).ok();
    }

    /// A line without an id: the server answers nothing to it.
    pub fn notify(&self, method: &str) {
        self.send(js::stringify(&json!({ "jsonrpc": "2.0", "method": method })));
    }

    fn pump(&self, state: &mut State) {
        if state.ended.is_some() || state.current.is_some() {
            return;
        }
        let Some(id) = state.queue.pop_front() else { return };
        let Some(entry) = state.entries.get_mut(&id) else {
            return;
        };
        state.current = Some(id);
        if let Some(record) = &mut entry.record {
            record.at = Instant::now();
        }
        if let Some(line) = entry.waiting.take() {
            self.send(line);
        }
    }

    /// Ends the wait for a request, once. Gives the report to make, outside the lock.
    fn finish(&self, state: &mut State, id: u64, outcome: Outcome, by_timeout: bool) -> Option<Report> {
        let entry = state.entries.remove(&id)?;
        let sent = entry.waiting.is_none();
        if !sent {
            state.queue.retain(|queued| *queued != id);
        }
        let report = entry
            .record
            .filter(|_| sent)
            .map(|record| report_of(record, &outcome, by_timeout));
        if state.current == Some(id) {
            state.current = None;
        }
        // Nobody listens where the wait was dropped.
        entry.answer.send(outcome).ok();
        self.pump(state);
        report
    }

    fn tell(&self, report: Option<Report>) {
        if let (Some(on_activity), Some(report)) = (&self.report, report) {
            on_activity(&report);
        }
    }

    /// Ends the wait; a call that was sent is cancelled, so the server can stop its work.
    fn abandon(&self, id: u64, outcome: Outcome, by_timeout: bool) {
        let report = {
            let mut state = self.lock();
            if state
                .entries
                .get(&id)
                .is_some_and(|entry| entry.call && entry.waiting.is_none())
            {
                let params = json!({ "requestId": id, "reason": CANCEL_REASON });
                let cancel = json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": params });
                self.send(js::stringify(&cancel));
            }
            self.finish(&mut state, id, outcome, by_timeout)
        };
        self.tell(report);
    }

    pub async fn request(&self, method: &str, params: Value, options: RequestOptions) -> Outcome {
        let (answer, mut answered) = oneshot::channel();
        let id = {
            let mut state = self.lock();
            if let Some(end) = &state.ended {
                return Outcome::Ended(end.clone());
            }
            if options.stop.as_ref().is_some_and(|stop| *stop.borrow()) {
                return Outcome::TimedOut;
            }
            state.last_id += 1;
            let id = state.last_id;
            let record = self.report.as_ref().map(|_| Record {
                step: method.to_owned(),
                tool: (method == "tools/call")
                    .then(|| params["name"].as_str().map(str::to_owned))
                    .flatten(),
                limit_ms: options.limit_ms,
                at: Instant::now(),
            });
            let line = js::stringify(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
            let waiting = (!options.unqueued).then(|| line.clone());
            state.entries.insert(
                id,
                Entry {
                    answer,
                    call: options.call,
                    waiting,
                    record,
                },
            );
            if options.unqueued {
                self.send(line);
            } else {
                state.queue.push_back(id);
                self.pump(&mut state);
            }
            id
        };
        let _guard = Guard { session: self, id };
        let by_timeout = tokio::select! {
            biased;
            outcome = &mut answered => return outcome.unwrap_or(Outcome::TimedOut),
            () = stop_of(options.stop) => false,
            () = at(options.deadline) => true,
        };
        self.abandon(id, Outcome::TimedOut, by_timeout);
        answered.await.unwrap_or(Outcome::TimedOut)
    }

    /// One message of the server, `bytes` long as it was received.
    pub fn receive(&self, message: &Value, bytes: usize) {
        let Some(message) = message.as_object() else { return };
        if let Some(method) = message.get("method").and_then(Value::as_str) {
            if let Some(id) = message.get("id").filter(|id| id.is_string() || id.is_number())
                && self.backlog.load(Ordering::SeqCst) <= ANSWER_BACKLOG
            {
                self.send(js::stringify(&server_answer(id, method)));
            }
            return;
        }
        // An id of ours is a whole number; a text "1" is none.
        let id = message
            .get("id")
            .and_then(Value::as_f64)
            .filter(|id| id.fract() == 0.0 && *id >= 1.0);
        let Some(id) = id else { return };
        let id = id as u64;
        let report = {
            let mut state = self.lock();
            if state.entries.get(&id).is_none_or(|entry| entry.waiting.is_some()) {
                return;
            }
            self.finish(&mut state, id, answer_of(message, bytes), false)
        };
        self.tell(report);
    }

    /// A line that was too large or no JSON: the request in flight owns it.
    pub fn fault(&self, outcome: Outcome) {
        let current = self.lock().current;
        if let Some(id) = current {
            self.abandon(id, outcome, false);
        }
    }

    /// The server is gone: every request gets the end, and each watcher is told once.
    pub fn end(&self, end: End) {
        let (reports, watchers) = {
            let mut state = self.lock();
            state.ended = Some(end.clone());
            let ids: Vec<u64> = state.entries.keys().copied().collect();
            let reports: Vec<Report> = ids
                .into_iter()
                .filter_map(|id| self.finish(&mut state, id, Outcome::Ended(end.clone()), false))
                .collect();
            (reports, std::mem::take(&mut state.watchers))
        };
        self.out.send(Write::Close).ok();
        for report in reports {
            self.tell(Some(report));
        }
        for watcher in watchers {
            watcher(&end);
        }
    }

    pub fn on_end(&self, watcher: Watcher) {
        let mut state = self.lock();
        match state.ended.clone() {
            Some(end) => {
                tokio::spawn(async move { watcher(&end) });
            }
            None => state.watchers.push(watcher),
        }
    }
}
