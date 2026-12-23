//! The server side of a reconnect (in src/start.js): the control socket and the order of one request. What a reconnect
//! does with a slot is `start.rs`, behind `Run`; this file never sees a slot.

use std::sync::Arc;

use ksp_base::text::clip;
use ksp_base::traits::Boxed;
use ksp_wire::control::{ControlSend, ControlServer, Message, REQUEST_TIMEOUT, start_control_server};

use crate::screen_host::{Reconnect, Reply};

/// How the reconnect of one target ended.
pub(crate) struct Done {
    /// The label of the kind.
    pub label: String,
    /// The result after `KIND NAME `: `UP`, `WARN ...` or `SKIPPED ...`.
    pub said: String,
    /// The WARN lines of a target left open that are sent before the result, as errors (`slot.earlier`).
    pub earlier: Vec<String>,
    /// The target is open: the request ends with 0.
    pub open: bool,
}

/// The run, as a reconnect needs it; `start.rs` implements it.
pub(crate) trait Run: Send + Sync {
    /// Waits until every session of the start is ready; false: a stop came, and nothing is done or sent.
    fn ready(&self) -> Boxed<'_, bool>;

    /// Whether a stop came: the result of a reconnect that a stop cut reaches no command.
    fn stopping(&self) -> bool {
        false
    }

    /// The whole reconnect of a port of the owner, with its credentials and the session file: what to send, its end
    /// too. None: `name` is no port.
    fn port(&self, name: &str, send: Reply) -> Option<Boxed<'static, Vec<Message>>>;

    /// `requestedSlot` and `beginReconnect` at once, then the rest in the future: the calls, the cluster, the close, the
    /// open again, the session files, and `failedInside`. The error is the text to send before `end 1`.
    fn target(&self, name: &str, send: Reply) -> Result<Boxed<'static, Done>, String>;
}

// The longest text of a result line: far below the line limit of the control socket, also when every sign of it is
// written as `\uXXXX`.
const RESULT_MAX: usize = 2000;

async fn answer(run: Arc<dyn Run>, name: String, send: Reply) -> bool {
    // With several projects a reconnect begins only once every session is ready: before, another session may be at a
    // question of the shared terminal or store. At a stop nothing is sent, so the command sees the connection close.
    if !run.ready().await {
        return true;
    }
    if let Some(port) = run.port(&name, send.clone()) {
        let messages = port.await;
        // At a stop the connection of Node is gone by now, so nothing of the result reaches the command.
        if run.stopping() {
            return true;
        }
        for message in messages {
            send(&message);
        }
        return true;
    }
    let target = match run.target(&name, send.clone()) {
        Ok(target) => target,
        Err(refused) => {
            send(&Message::Error(refused));
            send(&Message::End(false));
            return true;
        }
    };
    let done = target.await;
    if run.stopping() {
        return true;
    }
    let label = done.label;
    // A target left open: each WARN line of its open but the result goes first, so that none is kept from the command.
    if done.open {
        for text in &done.earlier {
            send(&Message::Error(clip(
                &format!("{label} {name} WARN {text}"),
                RESULT_MAX,
            )));
        }
    }
    // The result line, then the end, last. A command that left gets neither: the reconnect is done all the same.
    send(&Message::Line(clip(
        &format!("{label} {name} {}", done.said),
        RESULT_MAX,
    )));
    send(&Message::End(done.open));
    true
}

/// `reconnect(name, send)`, which the control socket and the screen call. `start` wraps it: it spawns each call and
/// keeps it, so that a stop waits for the ones that run, and gives false for one that failed.
pub(crate) fn reconnect(run: Arc<dyn Run>) -> Reconnect {
    Arc::new(move |name, send| Box::pin(answer(run.clone(), name, send)))
}

/// The control server with this handle; `start` closes it first of all at its end.
pub(crate) fn control_server(socket: &str, handle: Reconnect) -> Result<ControlServer, String> {
    let serve = move |name, sender: ControlSend, _stop| -> Boxed<'static, ()> {
        let send: Reply = Arc::new(move |message: &Message| sender.send(message));
        let going = handle(name, send.clone());
        Box::pin(async move {
            if !going.await {
                send(&Message::End(false));
            }
        })
    };
    start_control_server(socket, Arc::new(serve), REQUEST_TIMEOUT)
}

#[cfg(test)]
#[path = "reconnect_tests.rs"]
mod tests;
