//! The server side of a reconnect (in src/start.js): the control socket and the order of one request. What a reconnect
//! does with a slot is `start.rs`, behind `Run`; this file never sees a slot.

use std::sync::Arc;

use ksp_base::traits::Boxed;
use ksp_wire::control::{ControlServer, Message};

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

    /// The whole reconnect of a port of the owner, with its credentials and the session file: what to send, its end
    /// too. None: `name` is no port.
    fn port(&self, name: &str, send: Reply) -> Option<Boxed<'static, Vec<Message>>>;

    /// `requestedSlot` and `beginReconnect` at once, then the rest in the future: the calls, the cluster, the close, the
    /// open again, the session files, and `failedInside`. The error is the text to send before `end 1`.
    fn target(&self, name: &str, send: Reply) -> Result<Boxed<'static, Done>, String>;
}

/// `reconnect(name, send)`, which the control socket and the screen call. `start` wraps it: it spawns each call and
/// keeps it, so that a stop waits for the ones that run.
pub(crate) fn reconnect(run: Arc<dyn Run>) -> Reconnect {
    todo!()
}

/// The control server with this handle; `start` closes it first of all at its end.
pub(crate) fn control_server(socket: &str, handle: Reconnect) -> Result<ControlServer, String> {
    todo!()
}
