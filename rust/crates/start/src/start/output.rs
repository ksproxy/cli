//! What `start` writes: the lines of its targets and calls, as rows of the table of the opening or as log lines, and the
//! entries of the audit log behind them.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ksp_base::audit::{StreamOptions, append_audit, log_options_for};
use ksp_base::traits::Say;
use ksp_base::{Env, Object, time};
use ksp_wire::log_format::{Format, LineOptions, LogPrinter, Named, Said};
use serde_json::{Value, json};

use crate::io::{Io, Stream};
use crate::live::{RowInfo, Rows, Started, Which};
use crate::table::{ChosenName, StartTable};

// The lines of a target that are rows of the table of the opening part while it runs.
const TABLE_EVENTS: [&str; 5] = [
    "target_opening",
    "target_up",
    "target_skipped",
    "target_warn",
    "target_review",
];

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn now() -> String {
    time::iso_string(time::now_ms())
}

/// The calls of the session that ended, for CLOSING.
#[derive(Default, Clone, Copy)]
pub(super) struct Counts {
    pub ok: u64,
    pub failed: u64,
    pub denied: u64,
}

pub(super) struct Output {
    io: Io,
    /// The streams already write through the rows: those of `start_many`, with the prefix of a project.
    line_streams: bool,
    env: Mutex<Env>,
    pub rows: Rows,
    printer: Mutex<LogPrinter>,
    pub table: Mutex<Option<StartTable>>,
    pub project: Option<String>,
    log_json: bool,
    // The lines of this project are log lines again: it has opened its targets.
    own_rows_done: AtomicBool,
    alive: [AtomicBool; 2],
    // One line at a time, so that a row is noted and written together.
    writing: Mutex<()>,
    /// The audit log, once this run owns it.
    pub audit: Mutex<Option<String>>,
    pub counts: Mutex<Counts>,
    // Called when a stream is closed: the run stops.
    closed: Box<dyn Fn() + Send + Sync>,
}

pub(super) struct OutputSetup {
    pub io: Io,
    pub line_streams: bool,
    pub env: Env,
    pub rows: Rows,
    pub printer: LogPrinter,
    pub table: Option<StartTable>,
    pub project: Option<String>,
    pub format: Option<Format>,
    pub closed: Box<dyn Fn() + Send + Sync>,
}

impl Output {
    pub fn new(setup: OutputSetup) -> Output {
        Output {
            io: setup.io,
            line_streams: setup.line_streams,
            env: Mutex::new(setup.env),
            rows: setup.rows,
            printer: Mutex::new(setup.printer),
            table: Mutex::new(setup.table),
            project: setup.project,
            log_json: setup.format == Some(Format::Json),
            own_rows_done: AtomicBool::new(false),
            alive: [AtomicBool::new(true), AtomicBool::new(true)],
            writing: Mutex::new(()),
            audit: Mutex::new(None),
            counts: Mutex::default(),
            closed: setup.closed,
        }
    }

    pub fn set_names(&self, chosen: &[ChosenName]) {
        let names = chosen.iter().map(|one| Named::Target {
            project: one.project.as_deref(),
            target: &one.target,
        });
        lock(&self.printer).set_names(names);
    }

    pub fn table(&self) -> Option<StartTable> {
        lock(&self.table).clone()
    }

    pub fn done_with_table(&self) {
        self.own_rows_done.store(true, Ordering::SeqCst);
    }

    fn table_rows(&self) -> Option<StartTable> {
        if self.own_rows_done.load(Ordering::SeqCst) {
            return None;
        }
        self.table().filter(StartTable::running)
    }

    fn alive(&self, name: Which) -> &AtomicBool {
        let [out, err] = &self.alive;
        match name {
            Which::Stdout => out,
            Which::Stderr => err,
        }
    }

    // The stream that a line is written through, and whose width and colour it takes.
    fn shaped(&self, name: Which) -> Arc<dyn Stream> {
        if !self.line_streams {
            return self.rows.stream(name);
        }
        match name {
            Which::Stdout => self.io.stdout.clone(),
            Which::Stderr => self.io.stderr.clone(),
        }
    }

    pub fn shape(&self, name: Which) -> StreamOptions {
        let stream = self.shaped(name);
        log_options_for(stream.is_tty(), stream.columns(), &lock(&self.env))
    }

    /// Whether a line is being written now.
    #[cfg(test)]
    pub fn writing_held(&self) -> bool {
        matches!(self.writing.try_lock(), Err(std::sync::TryLockError::WouldBlock))
    }

    // A write that fails closes the stream and stops the run. True for the first failure of the stream: who holds
    // `writing` tells the run once it is free, as the run closes the screen.
    fn closes(&self, name: Which) -> bool {
        self.alive(name).swap(false, Ordering::SeqCst)
    }

    fn tell_closed(&self, first: bool) {
        if first {
            (self.closed)();
        }
    }

    /// `write`; `whole`: whole lines of the log, which keep no prefix of a project.
    pub fn write(&self, name: Which, text: &str, whole: bool) {
        let first = self.put(name, text, whole);
        self.tell_closed(first);
    }

    fn put(&self, name: Which, text: &str, whole: bool) -> bool {
        if !self.alive(name).load(Ordering::SeqCst) {
            return false;
        }
        let failed = if whole {
            self.rows.text(name, text);
            self.rows.failed(name)
        } else {
            self.shaped(name).write(text).is_err()
        };
        failed && self.closes(name)
    }

    pub fn say(&self, text: &str) {
        self.write(Which::Stderr, &format!("{text}\n"), false);
    }

    pub fn out(&self, text: &str) {
        self.write(Which::Stdout, text, false);
    }

    /// Entries are written to the audit log once the run owns it.
    pub fn record(&self, entry: Object) -> Object {
        let mut full = Object::new();
        full.insert("ts".into(), now().into());
        full.extend(entry);
        if let Some(file) = lock(&self.audit).clone() {
            // The log is best effort.
            append_audit(&file, &full).ok();
        }
        full
    }

    /// The line of an entry, as wide and coloured as the stream it goes to allows: a row of the table while it runs, for
    /// a line of a target, else a log line.
    pub fn show(&self, full: &Object, stream: Which, given: Option<u64>) {
        let shape = self.shape(stream);
        let event = full.get("event").and_then(Value::as_str);
        let table = self
            .table_rows()
            .filter(|_| event.is_some_and(|event| TABLE_EVENTS.contains(&event)));
        let writing = lock(&self.writing);
        let (id, line) = match table {
            Some(table) => {
                let width = usize::try_from(shape.width).ok();
                (None, Some(table.row(full, self.project.as_deref(), width, shape.color)))
            }
            None => {
                let id = given.unwrap_or_else(|| self.rows.id());
                let how = LineOptions {
                    width: Some(shape.width),
                    color: shape.color,
                    name: None,
                    show_id: self.rows.is_terminal(stream),
                };
                (Some(id), lock(&self.printer).line(full, how))
            }
        };
        let Some(line) = line else {
            return;
        };
        self.rows.record(RowInfo {
            id,
            entry: Some(full.clone()),
            said: None,
            project: self.project.clone(),
            stream,
        });
        let first = self.put(stream, &format!("{line}\n"), true);
        drop(writing);
        self.tell_closed(first);
    }

    /// The OPENING entry goes to the log file only: its line on the screen is that of the notice.
    pub fn lifecycle(&self, entry: Object) {
        let opening = entry.get("event").and_then(Value::as_str) == Some("target_opening");
        let full = self.record(entry);
        if !opening {
            self.show(&full, Which::Stderr, None);
        }
    }

    /// `ctx.say` of the open of one target: a line about it on stderr, never clipped and never in the audit log. While
    /// the table runs, a line that the kind marks as the output of another program is cut at the width of stderr.
    pub fn said(&self, kind: &str, target: &str, text: &str, output: bool) {
        let ts = now();
        let running = self.table().filter(StartTable::running);
        let width = (output && running.is_some())
            .then(|| usize::try_from(self.shape(Which::Stderr).width).ok())
            .flatten();
        let writing = lock(&self.writing);
        let line = match self.table_rows() {
            Some(table) => table.said(kind, target, text, self.project.as_deref(), width),
            None => {
                let id = self.rows.id();
                let said = Said {
                    ts: &ts,
                    kind,
                    target,
                    text,
                };
                let line = lock(&self.printer).said(said, width, self.rows.is_terminal(Which::Stderr));
                let said = json!({ "ts": ts, "kind": kind, "target": target, "text": text });
                self.rows.record(RowInfo {
                    id: Some(id),
                    entry: None,
                    said: said.as_object().cloned(),
                    project: self.project.clone(),
                    stream: Which::Stderr,
                });
                line
            }
        };
        let first = self.put(Which::Stderr, &format!("{line}\n"), true);
        drop(writing);
        self.tell_closed(first);
    }

    pub fn say_about(self: &Arc<Self>, kind: &'static str, target: &str) -> Say {
        let (out, target) = (self.clone(), target.to_owned());
        Arc::new(move |text: &str, output: bool| out.said(kind, &target, text, output))
    }

    // The STARTED row of a call, at once on a terminal and in no other output: it takes an id that the row of the result
    // keeps.
    fn started(&self, entry: &Object) {
        let call = entry.get("callId").and_then(Value::as_str);
        let Some(call) = call.filter(|_| self.rows.is_terminal(Which::Stdout) && !self.log_json) else {
            return;
        };
        let writing = lock(&self.writing);
        let id = self.rows.id();
        let Some(text) = self.call_line(entry) else {
            return;
        };
        self.rows.record(RowInfo {
            id: Some(id),
            entry: Some(entry.clone()),
            said: None,
            project: self.project.clone(),
            stream: Which::Stdout,
        });
        let mut first = false;
        if self.alive(Which::Stdout).load(Ordering::SeqCst) {
            self.rows.started(
                Which::Stdout,
                Started {
                    call_id: call.to_owned(),
                    id,
                    text,
                    ts: entry.get("ts").and_then(Value::as_str).map(str::to_owned),
                },
            );
            first = self.rows.failed(Which::Stdout) && self.closes(Which::Stdout);
        }
        drop(writing);
        self.tell_closed(first);
    }

    fn call_line(&self, entry: &Object) -> Option<String> {
        let shape = self.shape(Which::Stdout);
        let how = LineOptions {
            width: Some(shape.width),
            color: shape.color,
            name: None,
            show_id: true,
        };
        lock(&self.printer).line(entry, how)
    }

    // The result of a call: in the place of its STARTED row, with the time of its start, when that is sure; else a new
    // row with the id of the call.
    fn result(&self, entry: &Object) {
        let call = entry.get("callId").and_then(Value::as_str);
        let Some(slot) = call.and_then(|call| self.rows.take(call)) else {
            self.show(entry, Which::Stdout, None);
            return;
        };
        let mut timed = entry.clone();
        match &slot.ts {
            Some(ts) => drop(timed.insert("ts".into(), ts.clone().into())),
            None => drop(timed.shift_remove("ts")),
        }
        let writing = lock(&self.writing);
        let Some(text) = self.call_line(&timed) else {
            return;
        };
        self.rows.record(RowInfo {
            id: Some(slot.id),
            entry: Some(entry.clone()),
            said: None,
            project: self.project.clone(),
            stream: Which::Stdout,
        });
        if !self.alive(Which::Stdout).load(Ordering::SeqCst) {
            return;
        }
        let replaced = (slot.replace)(&text);
        if self.rows.failed(Which::Stdout) {
            let first = self.closes(Which::Stdout);
            drop(writing);
            self.tell_closed(first);
        } else if !replaced {
            drop(writing);
            self.show(entry, Which::Stdout, Some(slot.id));
        }
    }

    /// One entry that the follower of the log read.
    pub fn entry(&self, entry: &Object) {
        let event = entry.get("event").and_then(Value::as_str);
        match event {
            // The rows that ksproxy expose writes, beside the lists that an agent asked for.
            Some("list" | "session_exposed" | "session_unexposed") => {
                self.show(entry, Which::Stdout, None);
                return;
            }
            Some("call_start") => return self.started(entry),
            _ => {}
        }
        if entry.get("event").is_some() && event != Some("call") {
            return;
        }
        {
            let mut counts = lock(&self.counts);
            let text = |key: &str| entry.get(key).and_then(Value::as_str);
            let failed = entry.get("spawnError").is_some_and(|error| !error.is_null())
                || entry.get("timedOut") == Some(&Value::Bool(true))
                || entry.get("exitCode").and_then(Value::as_f64) != Some(0.0);
            if text("decision") == Some("refused") {
                counts.denied += 1;
            } else if failed {
                counts.failed += 1;
            } else {
                counts.ok += 1;
            }
        }
        self.result(entry);
    }
}
