//! src/web/tester-route.js: the rule test of the page, on the side of the page process. POST /api/test gives each body to
//! `ask`, which checks it, makes the one line that start takes, {test: {id, mode, project, kind, name, input, logged}},
//! writes it to start through `send`, and gives the answer of start, {tested: {id, answer}}, which `answer` takes.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ksp_base::time::now_ms;
use ksp_base::traits::{Boxed, Kinds};
use ksp_base::{Object, js};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::task::AbortHandle;

use crate::state::State;

/// The most bytes of the body of a rule test.
pub(crate) const MAX_TEST_BODY: usize = 4096;

/// One test is with start at a time, at most `queue` wait behind it, and at most `per_second` are taken in a second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    pub timeout: Duration,
    pub queue: usize,
    pub per_second: usize,
    pub input_chars: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            timeout: Duration::from_millis(2000),
            queue: 4,
            per_second: 5,
            input_chars: 1000,
        }
    }
}

/// What the test reads of the state of the page.
pub(crate) trait TestState: Send + Sync {
    fn projects(&self) -> Vec<String>;
    fn test_line(&self, project: &str, at: &str) -> Option<Value>;

    /// `kindOfLabel`: the kind key of the target `name` with that label of a project.
    fn kind_of_label(&self, project: &str, label: &str, name: &str) -> Option<String> {
        let _ = (project, label, name);
        None
    }
}

/// The time in ms, and a wait until a time.
pub(crate) trait Clock: Send + Sync {
    fn now(&self) -> i64;
    fn until(&self, at: i64) -> Boxed<'static, ()>;
}

pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        now_ms()
    }

    fn until(&self, at: i64) -> Boxed<'static, ()> {
        let wait = u64::try_from(at - now_ms()).unwrap_or_default();
        Box::pin(tokio::time::sleep(Duration::from_millis(wait)))
    }
}

// The fixed texts of the codes, and the status of each.
const ERRORS: [(&str, &str, u16); 7] = [
    ("bad_request", "the test is not valid", 400),
    ("too_large", "the test is too large", 413),
    ("busy", "a test is running; try again in a moment", 429),
    ("timeout", "the test took too long", 503),
    ("unknown_target", "no such target in this start", 404),
    ("closed", "the target is not open", 409),
    UNSUPPORTED,
];
const UNSUPPORTED: (&str, &str, u16) = ("unsupported", "this test is not available for this target", 422);
const NAME_MAX: usize = 200;

#[cfg(test)]
pub(crate) fn status_of(code: &str) -> Option<u16> {
    let found = ERRORS.iter().find(|(known, ..)| *known == code);
    found.map(|(_, _, status)| *status)
}

/// The status and the value of a test that failed with a code; a code that is none is `unsupported`.
pub(crate) fn failed(code: &str) -> (u16, Value) {
    let found = ERRORS.iter().find(|(known, ..)| *known == code);
    let (code, error, status) = *found.unwrap_or(&UNSUPPORTED);
    (status, json!({"ok": false, "code": code, "error": error}))
}

fn name_of(value: Option<&Value>) -> Option<&str> {
    let name = value?.as_str()?;
    (!name.is_empty() && js::len(name) <= NAME_MAX).then_some(name)
}

// The size of an input in characters: a text's length, the words of a list joined by spaces, an object as JSON. None for
// anything else.
fn size_of(input: &Value) -> Option<usize> {
    match input {
        Value::String(text) => Some(js::len(text)),
        Value::Array(words) => {
            let words: Option<Vec<&str>> = words.iter().map(Value::as_str).collect();
            Some(js::len(&words?.join(" ")))
        }
        Value::Object(_) => Some(js::len(&js::stringify(input))),
        _ => None,
    }
}

/// /^\d+:\d+:\d+$/: device:inode:offset.
pub(crate) fn is_place(at: &str) -> bool {
    let parts: Vec<&str> = at.split(':').collect();
    let digits = |part: &&str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    parts.len() == 3 && parts.iter().all(digits)
}

/// The message to start for a body, without its id, or the code of a body that is not a test.
pub(crate) fn message_of(
    kinds: &Kinds,
    body: &Value,
    state: &dyn TestState,
    input_chars: usize,
) -> Result<Value, &'static str> {
    const BAD: &str = "bad_request";
    let body = body.as_object().ok_or(BAD)?;
    let mode = body.get("mode").and_then(Value::as_str).ok_or(BAD)?;
    let fields: &[&str] = match mode {
        "try" => &["mode", "project", "kind", "name", "input"],
        "examples" => &["mode", "project", "kind", "name"],
        "line" => &["mode", "project", "at"],
        _ => return Err(BAD),
    };
    if body.len() != fields.len() || !fields.iter().all(|key| body.contains_key(*key)) {
        return Err(BAD);
    }
    let project = name_of(body.get("project")).ok_or(BAD)?;
    if !state.projects().iter().any(|known| known == project) {
        return Err("unknown_target");
    }
    if mode == "line" {
        let at = body
            .get("at")
            .and_then(Value::as_str)
            .filter(|at| is_place(at))
            .ok_or(BAD)?;
        let line = state.test_line(project, at).ok_or(BAD)?;
        let part = |key: &str| line.get(key).cloned().unwrap_or_default();
        return Ok(json!({
            "mode": mode, "project": project, "kind": part("kind"), "name": part("name"), "input": part("input"),
            "logged": part("logged"),
        }));
    }
    let name = name_of(body.get("name")).ok_or(BAD)?;
    // The kind key of the label that the page shows (ssh, kube, pg ...), or of a target of an own kind.
    let label = body.get("kind").ok_or(BAD)?;
    let known = kinds
        .iter()
        .find(|kind| label.as_str() == Some(kind.names().label))
        .map(|kind| kind.names().key.to_owned());
    let kind = known
        .or_else(|| state.kind_of_label(project, &js::try_to_text(label)?, name))
        .ok_or(BAD)?;
    let input = if mode == "try" {
        let input = body.get("input").ok_or(BAD)?;
        if size_of(input).ok_or(BAD)? > input_chars {
            return Err("too_large");
        }
        input.clone()
    } else {
        Value::Null
    };
    Ok(json!({
        "mode": mode, "project": project, "kind": kind, "name": name, "input": input, "logged": null,
    }))
}

/// Writes one line to start.
pub(crate) type Sender = Arc<dyn Fn(&Value) + Send + Sync>;

// One test that was taken and has no answer yet.
struct Job {
    key: u64,
    // The id of its line to start; None while it waits.
    id: Option<u64>,
    message: Value,
    deadline: i64,
    done: oneshot::Sender<(u16, Value)>,
    timer: AbortHandle,
}

impl Job {
    fn finish(self, result: (u16, Value)) {
        self.timer.abort();
        // One that nobody waits for any more is dropped.
        self.done.send(result).ok();
    }
}

#[derive(Default)]
struct Asking {
    in_flight: Option<Job>,
    waiting: VecDeque<Job>,
    // The times of the tests taken in the last second.
    taken: VecDeque<i64>,
    keys: u64,
    ids: u64,
}

struct Shared {
    kinds: Arc<Kinds>,
    send: Sender,
    state: Arc<dyn TestState>,
    limits: Limits,
    clock: Arc<dyn Clock>,
    asking: Mutex<Asking>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Asking> {
        self.asking.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn dispatch(&self, asking: &mut Asking, mut job: Job) {
        asking.ids += 1;
        job.id = Some(asking.ids);
        let mut test = Object::new();
        test.insert("id".into(), asking.ids.into());
        if let Value::Object(message) = &job.message {
            test.extend(message.clone());
        }
        asking.in_flight = Some(job);
        // A line that cannot be written has no answer: the test times out.
        catch_unwind(AssertUnwindSafe(|| (self.send)(&json!({"test": test})))).ok();
    }

    // The one in flight is done: the next one goes. One whose time is up is not sent: start would decide it for nothing.
    fn next(&self, asking: &mut Asking) {
        let now = self.clock.now();
        while let Some(job) = asking.waiting.pop_front() {
            if now < job.deadline {
                self.dispatch(asking, job);
                return;
            }
            job.finish(failed("timeout"));
        }
    }

    fn time_out(&self, key: u64) {
        let mut asking = self.lock();
        let job = if asking.in_flight.as_ref().is_some_and(|job| job.key == key) {
            let job = asking.in_flight.take();
            self.next(&mut asking);
            job
        } else {
            let at = asking.waiting.iter().position(|job| job.key == key);
            at.and_then(|at| asking.waiting.remove(at))
        };
        if let Some(job) = job {
            job.finish(failed("timeout"));
        }
    }
}

/// The asker of the page process.
pub(crate) struct Asker {
    shared: Arc<Shared>,
}

// The waits end, as at a time limit.
impl Drop for Asker {
    fn drop(&mut self) {
        let mut asking = self.shared.lock();
        let in_flight = asking.in_flight.take();
        let jobs: Vec<Job> = in_flight.into_iter().chain(asking.waiting.drain(..)).collect();
        for job in jobs {
            job.finish(failed("timeout"));
        }
    }
}

impl Asker {
    pub(crate) fn new(
        kinds: Arc<Kinds>,
        send: Sender,
        state: Arc<dyn TestState>,
        limits: Limits,
        clock: Arc<dyn Clock>,
    ) -> Asker {
        let shared = Shared {
            kinds,
            send,
            state,
            limits,
            clock,
            asking: Mutex::default(),
        };
        Asker {
            shared: Arc::new(shared),
        }
    }

    /// The answer of one body: the status and the value, `{ok: true, ...}` as start built it, or `{ok: false, code,
    /// error}` with a fixed text. The test is taken when this is called, not when its answer is awaited. It needs a
    /// runtime.
    pub(crate) fn ask(&self, body: &Value) -> Boxed<'static, (u16, Value)> {
        let shared = &self.shared;
        let ready = |result| -> Boxed<'static, (u16, Value)> { Box::pin(std::future::ready(result)) };
        let built = catch_unwind(AssertUnwindSafe(|| {
            message_of(&shared.kinds, body, shared.state.as_ref(), shared.limits.input_chars)
        }));
        let message = match built.unwrap_or(Err("bad_request")) {
            Ok(message) => message,
            Err(code) => return ready(failed(code)),
        };
        let mut asking = shared.lock();
        let at = shared.clock.now();
        while asking.taken.front().is_some_and(|taken| at - taken >= 1000) {
            asking.taken.pop_front();
        }
        let full = asking.in_flight.is_some() && asking.waiting.len() >= shared.limits.queue;
        if asking.taken.len() >= shared.limits.per_second || full {
            return ready(failed("busy"));
        }
        asking.taken.push_back(at);
        asking.keys += 1;
        let key = asking.keys;
        let deadline = at + i64::try_from(shared.limits.timeout.as_millis()).unwrap_or(i64::MAX);
        let (done, answer) = oneshot::channel();
        let (weak, wait) = (Arc::downgrade(shared), shared.clock.until(deadline));
        let timer = tokio::spawn(async move {
            wait.await;
            if let Some(shared) = weak.upgrade() {
                shared.time_out(key);
            }
        });
        let job = Job {
            key,
            id: None,
            message,
            deadline,
            done,
            timer: timer.abort_handle(),
        };
        if asking.in_flight.is_none() {
            shared.dispatch(&mut asking, job);
        } else {
            asking.waiting.push_back(job);
        }
        Box::pin(async move { answer.await.unwrap_or_else(|_| failed("timeout")) })
    }

    /// An answer of start: only the one of the test that is with start, and only an object with ok.
    pub(crate) fn answer(&self, tested: &Value) {
        let shared = &self.shared;
        let mut asking = shared.lock();
        let id = tested.get("id").and_then(Value::as_u64);
        let ours = |job: &Job| id.is_some() && job.id == id;
        if !asking.in_flight.as_ref().is_some_and(ours) {
            return;
        }
        let Some(job) = asking.in_flight.take() else {
            return;
        };
        let value = tested.get("answer");
        let result = match value.and_then(|value| value.get("ok")).and_then(Value::as_bool) {
            Some(true) => (200, value.cloned().unwrap_or_default()),
            Some(false) => failed(value.and_then(|value| value.get("code")?.as_str()).unwrap_or_default()),
            None => failed("unsupported"),
        };
        shared.next(&mut asking);
        job.finish(result);
    }
}

impl TestState for State {
    fn projects(&self) -> Vec<String> {
        State::projects(self)
    }

    fn test_line(&self, project: &str, at: &str) -> Option<Value> {
        State::test_line(self, project, at)
    }

    fn kind_of_label(&self, project: &str, label: &str, name: &str) -> Option<String> {
        State::kind_of_label(self, project, label, name)
    }
}

#[cfg(test)]
#[path = "tester_route_tests.rs"]
mod tests;
