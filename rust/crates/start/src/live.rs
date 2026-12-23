//! src/start-live.js: the rows that `start` prints, and the rewriting of a STARTED row in place when its call ends.
//!
//! keys: one counter for the whole start process (every project of it), from 1. Every row has a key, which only the
//! screen of `start --interactive` uses to tell its rows apart; it is never shown.
//!
//! in place: a STARTED row is rewritten only while that is sure, by counting every terminal row written to the same
//! terminal since (a wrapped line by its display width against the columns): it must still be on the screen; the window
//! must not have been resized since; and nothing else may have written to that terminal since. Anything not sure makes
//! the row final ("frozen"), and the result is printed as a new row with the same key and the same call id.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ksp_base::opening_line::Exclusive;
use ksp_base::traits::{Boxed, OwnerTerminal, Stop, Turn, Typed};
use ksp_base::{Env, Object};
use ksp_wire::log_format::places_of;
use tokio::sync::broadcast::{self, error::TryRecvError};
use tokio::sync::watch;

use crate::io::{Io, Stream};
use crate::signals::{ProcessSignals, Signal};

const DEFAULT_COLUMNS: u64 = 120;
// The width that start cuts its lines at while the screen holds them: the screen cuts them at its own width.
const SCREEN_WIDTH: u64 = 100_000;
const DEFAULT_ROWS: u64 = 24;

// Without the colour codes of `status_color`, the only escape sequences that an own row holds: they take no place.
fn without_colour(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("\u{1b}[") {
        out.push_str(before);
        let code = after.find(|c: char| !c.is_ascii_digit() && c != ';');
        match code.and_then(|at| after.get(at..)?.strip_prefix('m')) {
            Some(next) => rest = next,
            None => {
                out.push_str("\u{1b}[");
                rest = after;
            }
        }
    }
    out + rest
}

// Signs whose width on a terminal is certain: ASCII, Latin letters and the ellipsis. Any other sign (a wide one, an
// emoji, a box drawing sign) may take another number of places than `places_of` says, so a line with one cannot be
// counted; neither can one with a control sign, which may move the cursor.
fn is_certain(sign: char) -> bool {
    matches!(sign, '\n' | ' '..='~' | '\u{a0}'..='\u{24f}' | '\u{2026}')
}

/// `rowsOf`: the rows of a text that ends in a newline on a terminal of `columns` places, or None when the count cannot
/// be trusted.
fn rows_of(text: &str, columns: u64) -> Option<u64> {
    if !text.ends_with('\n') {
        return None;
    }
    let plain = without_colour(text);
    let lines = plain.strip_suffix('\n')?;
    if !plain.chars().all(is_certain) {
        return None;
    }
    let rows = lines.split('\n').map(|line| {
        let places: usize = line.chars().map(places_of).sum();
        u64::try_from(places).map_or(u64::MAX, |places| places.div_ceil(columns.max(1)).max(1))
    });
    Some(rows.fold(0, u64::saturating_add))
}

/// `stdout` or `stderr`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
pub struct Rows(Arc<Shared>);

struct Shared {
    io: Io,
    dumb: bool,
    observe: Option<Observe>,
    state: Mutex<State>,
}

// The identity of the terminal of a stream, so that two streams of one terminal share a count.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Terminal {
    Device(u64),
    Stream(usize),
}

// The count of one terminal: `written` is the number of terminal rows written to it, `epoch` goes up at each barrier.
#[derive(Clone, Copy, Default)]
struct Place {
    written: u64,
    epoch: u64,
}

// A STARTED row that can still be rewritten.
struct Pending {
    name: Which,
    terminal: Terminal,
    at: u64,
    // None for a row written while a question held the terminal: never rewritten.
    epoch: Option<u64>,
    id: u64,
    ts: Option<String>,
}

struct State {
    counter: u64,
    places: HashMap<Terminal, Place>,
    pending: HashMap<String, Pending>,
    sink: Option<Arc<dyn Sink>>,
    // The questions and programs that hold the terminal now (guard): what they write is not counted.
    busy: u32,
    signals: broadcast::Receiver<Signal>,
    failed: [bool; 2],
    // True once a write to a real stream failed.
    broken: watch::Sender<bool>,
}

impl State {
    // Everything written to every terminal before now is final: a question, a prompt, anything that is not a row.
    fn barrier(&mut self) {
        for place in self.places.values_mut() {
            place.epoch += 1;
        }
    }

    // A resize: what was written before it may have been wrapped again, so every row is final. The signals are read
    // before each use of the count, so no task is needed and a row written after a resize is not touched by it.
    fn resized(&mut self) {
        loop {
            match self.signals.try_recv() {
                Ok(Signal::Resize) | Err(TryRecvError::Lagged(_)) => self.barrier(),
                Ok(_) => {}
                Err(TryRecvError::Empty | TryRecvError::Closed) => return,
            }
        }
    }
}

impl Shared {
    fn stream(&self, name: Which) -> &Arc<dyn Stream> {
        match name {
            Which::Stdout => &self.io.stdout,
            Which::Stderr => &self.io.stderr,
        }
    }

    fn terminal(&self, name: Which) -> Terminal {
        let stream = self.stream(name);
        match stream.device().filter(|_| stream.is_tty()) {
            Some(device) => Terminal::Device(device),
            None => Terminal::Stream(Arc::as_ptr(stream).cast::<u8>() as usize),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.resized();
        state
    }

    // Writes to the real stream; false when it is closed, which is kept for `failed`.
    fn send(&self, state: &mut State, name: Which, text: &str) -> std::io::Result<()> {
        let result = self.stream(name).write(text);
        if result.is_err() {
            state.failed[name as usize] = true;
            state.broken.send_replace(true);
        }
        result
    }

    // An own write and its count; a write that cannot be counted is a barrier. A STARTED row that scrolled off the top
    // or was frozen keeps its id until its call ends: `replace` then says no, and the result is a new row with that id.
    fn write(&self, state: &mut State, name: Which, text: &str) -> std::io::Result<()> {
        self.send(state, name, text)?;
        let columns = self.stream(name).columns().filter(|n| *n > 0);
        let rows = rows_of(text, columns.unwrap_or(DEFAULT_COLUMNS)).filter(|_| state.busy == 0);
        let place = state.places.entry(self.terminal(name)).or_default();
        match rows {
            Some(rows) => place.written = place.written.saturating_add(rows),
            None => place.epoch += 1,
        }
        Ok(())
    }

    // Puts `text` in the place of the STARTED row, when that is sure.
    fn replace(&self, row: &Pending, text: &str) -> bool {
        let mut state = self.lock();
        let height = self.stream(row.name).rows().filter(|n| *n > 0);
        let place = state.places.entry(row.terminal).or_default();
        let up = place.written.saturating_sub(row.at).saturating_add(1);
        if row.epoch != Some(place.epoch) || up > height.unwrap_or(DEFAULT_ROWS) - 1 {
            return false;
        }
        let bytes = format!("\u{1b}[{up}A\r\u{1b}[2K{text}\u{1b}[{up}B\r");
        self.send(&mut state, row.name, &bytes).is_ok()
    }
}

impl Rows {
    pub fn new(io: &Io, env: &Env, signals: &ProcessSignals, observe: Option<Observe>) -> Rows {
        Rows::with_signals(io, env, signals.subscribe(), observe)
    }

    fn with_signals(io: &Io, env: &Env, signals: broadcast::Receiver<Signal>, observe: Option<Observe>) -> Rows {
        Rows(Arc::new(Shared {
            io: io.clone(),
            dumb: env.get("TERM").is_some_and(|term| term == "dumb"),
            observe,
            state: Mutex::new(State {
                counter: 0,
                places: HashMap::new(),
                pending: HashMap::new(),
                sink: None,
                busy: 0,
                signals,
                failed: [false; 2],
                broken: watch::Sender::new(false),
            }),
        }))
    }

    /// Whether a write to this stream failed: the output is closed.
    pub(crate) fn failed(&self, name: Which) -> bool {
        self.0.lock().failed[name as usize]
    }

    /// Comes true once a write to either stream failed, as the `error` of a stream of Node: it is for every project.
    pub(crate) fn broken(&self) -> watch::Receiver<bool> {
        self.0.lock().broken.subscribe()
    }

    /// Whether rows can be rewritten and ids shown on this stream.
    pub(crate) fn is_terminal(&self, name: Which) -> bool {
        self.sink().is_some() || (self.0.stream(name).is_tty() && !self.0.dumb)
    }

    fn sink(&self) -> Option<Arc<dyn Sink>> {
        self.0.lock().sink.clone()
    }

    /// What a row is, for the screen.
    pub(crate) fn record(&self, row: RowInfo) {
        if let Some(observe) = &self.0.observe {
            observe(row);
        }
    }

    /// Whole lines of start's own log: past any prefix of a project, and counted.
    pub(crate) fn text(&self, name: Which, text: &str) {
        match self.sink() {
            Some(sink) => sink.text(name, text, true),
            // `failed` keeps the error.
            None => drop(self.0.write(&mut self.0.lock(), name, text)),
        }
    }

    /// The STARTED row of a call, kept for its end.
    pub(crate) fn started(&self, name: Which, row: Started) {
        if let Some(sink) = self.sink() {
            sink.started(row);
            return;
        }
        let terminal = self.0.terminal(name);
        let mut state = self.0.lock();
        if self.0.write(&mut state, name, &format!("{}\n", row.text)).is_err() {
            return;
        }
        let place = *state.places.entry(terminal).or_default();
        let pending = Pending {
            name,
            terminal,
            at: place.written,
            epoch: (state.busy == 0).then_some(place.epoch),
            id: row.id,
            ts: row.ts,
        };
        state.pending.insert(row.call_id, pending);
    }

    /// The STARTED row of a call that ended; None for a call that has none.
    pub(crate) fn take(&self, call_id: &str) -> Option<Slot> {
        if let Some(sink) = self.sink() {
            return sink.take(call_id);
        }
        let row = self.0.lock().pending.remove(call_id)?;
        let shared = self.0.clone();
        Some(Slot {
            id: row.id,
            ts: row.ts.clone(),
            replace: Box::new(move |text| shared.replace(&row, text)),
        })
    }

    /// The next key: every row has one, from 1.
    pub fn id(&self) -> u64 {
        let mut state = self.0.lock();
        state.counter += 1;
        state.counter
    }

    /// The sink takes the rows from now on. `Rows` keeps it until `detach`.
    pub fn attach(&self, sink: Arc<dyn Sink>) {
        let mut state = self.0.lock();
        state.barrier();
        state.pending.clear();
        state.sink = Some(sink);
    }

    pub fn detach(&self) {
        let sink = self.0.lock().sink.take();
        // Dropped outside the lock: its drop may call the rows.
        drop(sink);
    }

    /// The terminal of the questions, with each question and each program that takes the terminal made a barrier: what
    /// it writes is no row of start, and an ssh that asks for its password writes outside the process.
    pub fn guard(&self, terminal: Arc<dyn OwnerTerminal>) -> Arc<dyn OwnerTerminal> {
        Arc::new(Guarded {
            inner: terminal,
            rows: self.clone(),
        })
    }

    fn barrier(&self) {
        self.0.lock().barrier();
    }

    /// A stream that counts what is written to it.
    pub fn stream(&self, name: Which) -> Arc<dyn Stream> {
        Arc::new(Counted {
            rows: self.clone(),
            name,
        })
    }
}

// What `stream` gives: the stream that a line stream of `start_many` writes through, and that start writes its lines
// without an id through.
struct Counted {
    rows: Rows,
    name: Which,
}

impl Stream for Counted {
    fn write(&self, text: &str) -> std::io::Result<()> {
        match self.rows.sink() {
            Some(sink) => {
                sink.text(self.name, text, false);
                Ok(())
            }
            None => self.rows.0.write(&mut self.rows.0.lock(), self.name, text),
        }
    }
    fn is_tty(&self) -> bool {
        self.rows.sink().is_some() || self.rows.0.stream(self.name).is_tty()
    }
    fn columns(&self) -> Option<u64> {
        match self.rows.sink() {
            Some(_) => Some(SCREEN_WIDTH),
            None => self.rows.0.stream(self.name).columns(),
        }
    }
    fn rows(&self) -> Option<u64> {
        self.rows.0.stream(self.name).rows()
    }
    fn device(&self) -> Option<u64> {
        self.rows.0.stream(self.name).device()
    }
}

// The count of one question or program that holds the terminal, with a barrier before and after it, also when it is
// dropped half way.
struct Busy(Rows);

impl Busy {
    fn new(rows: &Rows) -> Busy {
        let mut state = rows.0.lock();
        state.barrier();
        state.busy += 1;
        drop(state);
        Busy(rows.clone())
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        let mut state = self.0.0.lock();
        state.busy -= 1;
        state.barrier();
    }
}

struct Guarded {
    inner: Arc<dyn OwnerTerminal>,
    rows: Rows,
}

struct GuardedTurn<'a> {
    // Dropped first: the terminal is given back before the count goes on.
    inner: Box<dyn Turn + 'a>,
    rows: Rows,
    _busy: Busy,
}

impl Turn for GuardedTurn<'_> {
    fn ask<'a>(&'a mut self, prompt: &'a str, stop: Option<Stop>) -> Boxed<'a, Typed> {
        self.rows.barrier();
        self.inner.ask(prompt, stop)
    }
    fn note(&mut self, text: &str) {
        self.rows.barrier();
        self.inner.note(text);
    }
    fn ended(&self) -> bool {
        self.inner.ended()
    }
}

// A line of start (the opening line) is no question and no barrier.
impl Exclusive for Guarded {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        self.inner.run(work)
    }
}

impl OwnerTerminal for Guarded {
    fn can_ask(&self) -> bool {
        self.inner.can_ask()
    }
    fn exclusive(&self, hidden: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        Box::pin(async move {
            let inner = self.inner.exclusive(hidden).await;
            Box::new(GuardedTurn {
                inner,
                rows: self.rows.clone(),
                _busy: Busy::new(&self.rows),
            }) as Box<dyn Turn>
        })
    }
    fn note(&self, text: &str) {
        let _busy = Busy::new(&self.rows);
        self.inner.note(text);
    }
    fn ctrl_c_cancels<'a>(
        &'a self,
        stop: Option<Stop>,
        before_block: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        self.inner.ctrl_c_cancels(stop, before_block, work)
    }
    fn stop(&self) {
        self.inner.stop();
    }
    fn stopped(&self) -> bool {
        self.inner.stopped()
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
