//! src/mcp-all.js: `ksproxy mcp --all-projects`, one server on stdin and stdout for every project. A call of one project
//! holds up no other: every message is read at once, and only the calls of the same project wait for each other, and
//! the calls of `list_targets` for each other.

use crate::all_projects::{AllProjects, Route, StampOfAll};
use crate::mcp::{Backend, How, Line, ListSource, ListWatch, handle_message, read_line, response_line, write_wait};
use crate::stdio::{Lines, Output, Signals, StopSwitch, next_signal};
use ksp_base::broker::Answer;
use ksp_base::traits::Boxed;
use ksp_base::{Env, js};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Mutex, PoisonError};
use std::task::Poll;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::oneshot;

// The queue of a call: that of its project, or (None) the one of `list_targets`. Each `list_targets` asks for the state
// of every target, and several at once would leave start no connection for a call.
type Queue = Option<Option<String>>;

struct Waiting {
    id: Value,
    turn: Option<oneshot::Sender<bool>>,
}

/// The calls that have not ended, each queue in the order they came: the first one runs, the others wait.
#[derive(Default)]
struct Queues(Mutex<HashMap<Queue, VecDeque<Waiting>>>);

impl Queues {
    // Puts the call of the request id at the end of a queue. It hears true when its turn has come, or false when it was
    // dropped while it waited.
    fn turn(&self, queue: Queue, id: Value) -> oneshot::Receiver<bool> {
        let (send, receive) = oneshot::channel();
        let mut queues = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let calls = queues.entry(queue).or_default();
        let mut turn = Some(send);
        if calls.is_empty()
            && let Some(first) = turn.take()
        {
            first.send(true).ok();
        }
        calls.push_back(Waiting { id, turn });
        receive
    }

    // The running call of a queue has ended: it is the turn of the next one.
    fn ended(&self, queue: &Queue) {
        let mut queues = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(calls) = queues.get_mut(queue) else { return };
        calls.pop_front();
        match calls.front_mut().and_then(|next| next.turn.take()) {
            Some(turn) => {
                turn.send(true).ok();
            }
            None if calls.is_empty() => {
                queues.remove(queue);
            }
            None => {}
        }
    }

    // Drops every waiting call whose id `dropped` names. A running call is never dropped.
    fn drop_waiting(&self, dropped: impl Fn(&Value) -> bool) {
        let mut queues = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for calls in queues.values_mut() {
            let mut kept = VecDeque::with_capacity(calls.len());
            for mut call in calls.drain(..) {
                match call.turn.take_if(|_| dropped(&call.id)) {
                    Some(turn) => {
                        turn.send(false).ok();
                    }
                    None => kept.push_back(call),
                }
            }
            *calls = kept;
        }
    }
}

// What became of the call of one message: the queue whose turn it took, and whether it was dropped.
#[derive(Default)]
struct Taken {
    queued: Option<Queue>,
    dropped: bool,
}

// `AllProjects` for one message: its call is asked for its queue and waits for its turn.
struct Queued<'a> {
    all: &'a AllProjects<'a>,
    queues: &'a Queues,
    id: Value,
    taken: &'a Mutex<Taken>,
}

impl Backend for Queued<'_> {
    fn instructions(&self) -> Result<String, String> {
        self.all.instructions()
    }

    fn tools(&self) -> Result<Vec<Value>, String> {
        self.all.tools()
    }

    fn call<'a>(&'a self, name: &'a str, args: &'a Value, how: How) -> Boxed<'a, Answer> {
        let route = self.all.route(name, args);
        let queue = match &route {
            Route::Answer(answer) => {
                let answer = answer.clone();
                return Box::pin(async { answer });
            }
            Route::List(_) => None,
            Route::Call(call) => Some(call.project.clone()),
        };
        // Here, so that the calls queue in the order their lines were read.
        let turn = self.queues.turn(queue.clone(), self.id.clone());
        Box::pin(async move {
            let come = turn.await == Ok(true);
            {
                let mut taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
                if come {
                    taken.queued = Some(queue);
                } else {
                    taken.dropped = true;
                }
            }
            if come {
                self.all.run(route, how).await
            } else {
                Answer {
                    text: String::new(),
                    is_error: true,
                }
            }
        })
    }
}

// One message and what answered it.
struct Done {
    message: Value,
    response: Option<Value>,
    queued: Option<Queue>,
    dropped: bool,
}

async fn take(message: Value, all: &AllProjects<'_>, queues: &Queues, how: How, list_changed: bool) -> Done {
    let taken = Mutex::default();
    let response = {
        let backend = Queued {
            all,
            queues,
            id: message.get("id").cloned().unwrap_or_default(),
            taken: &taken,
        };
        handle_message(&message, &backend, how, list_changed).await
    };
    let Taken { queued, dropped } = taken.into_inner().unwrap_or_else(PoisonError::into_inner);
    Done {
        message,
        response,
        queued,
        dropped,
    }
}

// The messages that are not done with. One that is done at once waits here too, so that every line that was read with
// it is looked at first, as Node does with a piece of input.
enum Open<'a> {
    Running(Pin<Box<dyn Future<Output = Done> + Send + 'a>>),
    Ready(Option<Box<Done>>),
}

impl Open<'_> {
    // Looks at it once; true when it is done.
    fn poll(&mut self, cx: &mut std::task::Context<'_>) -> bool {
        if let Open::Running(future) = self {
            match future.as_mut().poll(cx) {
                Poll::Ready(done) => *self = Open::Ready(Some(Box::new(done))),
                Poll::Pending => return false,
            }
        }
        true
    }
}

// The first message that is done, taken out.
async fn next_done(open: &mut Vec<Open<'_>>) -> Option<Box<Done>> {
    std::future::poll_fn(|cx| {
        let done = open.iter_mut().position(|message| message.poll(cx));
        match done.map(|at| open.remove(at)) {
            Some(Open::Ready(done)) => Poll::Ready(done),
            _ => Poll::Pending,
        }
    })
    .await
}

struct AllList<'a> {
    all: &'a AllProjects<'a>,
    env: &'a Env,
    stamps: StampOfAll,
}

impl ListSource for AllList<'_> {
    fn watches(&mut self) -> bool {
        true
    }
    fn stamp(&mut self) -> Result<String, String> {
        self.stamps.stamp(self.env)
    }
    fn tools(&mut self) -> Result<Vec<Value>, String> {
        self.all.tools()
    }
}

// Whether a message is the notification that the client needs the answer of a request no more, and that request.
fn cancelled(message: &Value) -> Option<Option<&Value>> {
    let is = |key: &str, value: &str| message.get(key).is_some_and(|v| v == value);
    (is("method", "notifications/cancelled") && is("jsonrpc", "2.0") && message.get("id").is_none())
        .then(|| message.get("params").and_then(|p| p.get("requestId")))
}

/// Serves until the input ends, the client is gone or a signal comes, and gives the exit code. `env` is that of the
/// process; a project that it names chooses nothing.
///
/// A call waits until each call of its project that came before has ended and its answer was written; a `list_targets`
/// waits in the same way for each one before it. Everything else is answered at once. A cancel drops a call that waits,
/// without an answer, and changes nothing for a running one. The end of the input, a client that is gone and a signal
/// are as for `serve`; the calls that wait are dropped at a stop.
///
/// The input may still be open then, so the caller ends the process.
pub async fn serve_all<R, W>(
    input: R,
    output: W,
    all: &AllProjects<'_>,
    env: &Env,
    poll: Duration,
    signals: &mut Signals,
) -> i32
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let (mut lines, mut out) = (Lines::new(input), Output::new(output));
    let mut switch = StopSwitch::default();
    let queues = Queues::default();
    let mut watch = ListWatch::new(AllList {
        all,
        env,
        stamps: StampOfAll::default(),
    });
    let mut ticks = tokio::time::interval(poll);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut open: Vec<Open<'_>> = Vec::new();
    let mut ended = false;
    loop {
        let stopped = switch.code().is_some();
        if stopped {
            queues.drop_waiting(|_| true);
        }
        if open.is_empty() && (stopped || (ended && out.idle())) {
            break;
        }
        tokio::select! {
            biased;
            number = next_signal(signals) => {
                if switch.signalled(number) { break }
            }
            written = out.drain(), if !stopped && !out.idle() => {
                if written.is_err() { switch.client_gone() }
            }
            line = lines.next(), if !stopped && !ended => match line {
                Ok(Some(line)) => {
                    if js::trim(&line).is_empty() {
                        continue;
                    }
                    match read_line(&line) {
                        Line::Answer(response) => {
                            if let Some(response) = response { out.push(&response_line(&response)) }
                        }
                        Line::Message(message) => {
                            // At once, before the next line: a cancel never reaches a call that comes after it.
                            if let Some(request) = cancelled(&message) {
                                // `===`: an object or a list equals none.
                                queues.drop_waiting(|id| {
                                    request.is_some_and(|r| r == id && !r.is_object() && !r.is_array())
                                });
                            }
                            let list_changed = watch.before(&message);
                            let how = How { origin: None, signal: Some(switch.signal()), stdio: true };
                            let mut taken = Open::Running(Box::pin(take(message, all, &queues, how, list_changed)));
                            // The first look puts a call into its queue.
                            std::future::poll_fn(|cx| {
                                taken.poll(cx);
                                Poll::Ready(())
                            })
                            .await;
                            open.push(taken);
                        }
                    }
                }
                Ok(None) => ended = true,
                Err(_) => switch.client_gone(),
            },
            done = next_done(&mut open), if !open.is_empty() => {
                let Some(done) = done else { continue };
                let watched = watch.started();
                watch.after(&done.message, done.response.as_ref());
                if watch.started() && !watched {
                    ticks.reset();
                }
                // Before the push: only an answer to an empty output is waited for.
                let wait = write_wait(&out);
                if let Some(response) = &done.response
                    && !done.dropped
                    && switch.code().is_none()
                {
                    out.push(&response_line(response));
                }
                if let Some(queue) = &done.queued {
                    // When the client is gone, the write has failed by then and the calls that wait are dropped, so
                    // none of them starts.
                    if switch.code().is_none()
                        && let Ok(Err(_)) = tokio::time::timeout(wait, out.drain()).await
                    {
                        switch.client_gone();
                    }
                    if switch.code().is_some() {
                        queues.drop_waiting(|_| true);
                    }
                    queues.ended(queue);
                }
            }
            _ = ticks.tick(), if !stopped && watch.started() => {
                if let Some(changed) = watch.tick() { out.push(changed) }
            }
        }
    }
    switch.code().unwrap_or(0)
}
