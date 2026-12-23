//! src/start-live.js: the rows that `start` prints, and the rewriting of a STARTED row in place when its call ends.

use std::sync::Arc;

use ksp_base::traits::OwnerTerminal;
use ksp_base::{Env, Object};

use crate::io::{Io, Stream};
use crate::signals::ProcessSignals;

/// `stdout` or `stderr`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Stdout,
    Stderr,
}

/// What a row is, for the full screen.
pub struct RowInfo {
    pub id: Option<u64>,
    /// The entry of a line of the log, or None for a line that a target says (`said`).
    pub entry: Option<Object>,
    /// `{ ts, kind, target, text }`.
    pub said: Option<Object>,
    pub project: Option<String>,
    pub stream: Which,
}

/// The STARTED row of a call.
pub struct Started {
    pub call_id: String,
    pub id: u64,
    pub text: String,
    /// The `ts` of the entry, as it has it.
    pub ts: Option<String>,
}

/// The place of the STARTED row of a call that ended.
pub struct Slot {
    pub id: u64,
    pub ts: Option<String>,
    /// True when it rewrote the row in place.
    pub replace: Box<dyn FnOnce(&str) -> bool + Send>,
}

/// The full screen, once it takes the rows (`rows.attach`). `Rows` holds no lock of its own while it calls a sink.
pub trait Sink: Send + Sync {
    /// Text of a stream; `whole`: whole lines of the log of start.
    fn text(&self, name: Which, text: &str, whole: bool);
    fn started(&self, row: Started);
    fn take(&self, call_id: &str) -> Option<Slot>;
}

/// `observe` of `makeRows`: told of each row before it is written.
pub type Observe = Arc<dyn Fn(RowInfo) + Send + Sync>;

/// The rows of one start process. A clone is the same rows. A resize (`Signal::Resize`) makes every STARTED row final.
#[derive(Clone)]
pub struct Rows(Arc<()>);

impl Rows {
    pub fn new(io: &Io, env: &Env, signals: &ProcessSignals, observe: Option<Observe>) -> Rows {
        todo!()
    }

    /// Whether rows can be rewritten and ids shown on this stream.
    pub(crate) fn is_terminal(&self, name: Which) -> bool {
        todo!()
    }

    /// What a row is, for the screen.
    pub(crate) fn record(&self, row: RowInfo) {
        todo!()
    }

    /// Whole lines of start's own log: past any prefix of a project, and counted.
    pub(crate) fn text(&self, name: Which, text: &str) {
        todo!()
    }

    /// The STARTED row of a call, kept for its end.
    pub(crate) fn started(&self, name: Which, row: Started) {
        todo!()
    }

    /// The STARTED row of a call that ended; None for a call that has none.
    pub(crate) fn take(&self, call_id: &str) -> Option<Slot> {
        todo!()
    }

    /// The next key: every row has one, from 1.
    pub fn id(&self) -> u64 {
        todo!()
    }

    /// The sink takes the rows from now on. `Rows` keeps it until `detach`.
    pub fn attach(&self, sink: Arc<dyn Sink>) {
        todo!()
    }

    pub fn detach(&self) {
        todo!()
    }

    /// The terminal of the questions, with each question and each program that takes the terminal made a barrier.
    pub fn guard(&self, terminal: Arc<dyn OwnerTerminal>) -> Arc<dyn OwnerTerminal> {
        todo!()
    }

    /// A stream that counts what is written to it.
    pub fn stream(&self, name: Which) -> Arc<dyn Stream> {
        todo!()
    }
}
