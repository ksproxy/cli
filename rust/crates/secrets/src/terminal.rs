//! src/terminal.js: hidden questions at the owner's terminal. What is typed is never shown.

mod own;
#[cfg(test)]
mod tests;

use crate::cleared::Cleared;
use ksp_base::opening_line::Exclusive;
use ksp_base::traits::{Boxed, OwnerTerminal, Stop, Turn, Typed, stopped};
use std::any::Any;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::{OwnedMutexGuard, watch};
use tokio::task::JoinHandle;

const ESC: char = '\u{1b}';
const CTRL_C: char = '\u{3}';
/// The most bytes of a typed value.
pub const MAX_TYPED_BYTES: usize = 65_536;

type Call = Arc<dyn Fn() + Send + Sync>;

/// The streams and signals of the process, as far as a question needs them; a stand-in in the tests.
pub trait Console: Send + Sync {
    /// Whether the input is a terminal.
    fn is_terminal(&self) -> bool;
    /// Sets raw mode, which the value takes back when it is dropped.
    fn raw(&self) -> io::Result<Box<dyn Any + Send>>;
    /// Begins to read the input; the value ends that when it is dropped.
    fn keys(&self) -> io::Result<Box<dyn Keys>>;
    /// Writes on the screen; one that is gone is passed over.
    fn write(&self, text: &str);
    /// What a Ctrl-C does to the process outside a question: raw mode swallows the key.
    fn interrupt(&self);
    /// Ends at a SIGTERM or SIGHUP that comes from now on.
    fn hung_up(&self) -> Boxed<'_, ()>;
}

/// The input while it is read.
pub trait Keys: Send {
    /// The next bytes as they came, none at the end of the input. Dropping the future loses nothing.
    fn next(&mut self) -> Boxed<'_, io::Result<Cleared>>;
    /// Ends the reading, and gives what was typed and not read, piece by piece.
    fn end(&mut self) -> Vec<Cleared>;
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// Where an escape sequence stands.
#[derive(Clone, Copy, PartialEq)]
enum Escape {
    No,
    /// After ESC.
    Started,
    /// Inside ESC [.
    Bracket,
    /// After ESC O.
    Letter,
}

// How a question ended.
#[derive(Clone, Copy, PartialEq)]
enum End {
    Enter,
    CtrlC,
    /// The end of input, a signal or a stop.
    Quiet,
}

// The typing of one question.
struct Typing {
    // It has its whole room from the start, so that no part of a secret stays in memory that was given back.
    text: String,
    bytes: usize,
    max_bytes: usize,
    over: bool,
    escape: Escape,
    // True until the first byte that does not only continue a character.
    fresh: bool,
    // The start of a character whose end is still to come.
    begun: Vec<u8>,
}

impl Typing {
    fn new(max_bytes: usize) -> Self {
        Typing {
            text: String::with_capacity(max_bytes),
            bytes: 0,
            max_bytes,
            over: false,
            escape: Escape::No,
            fresh: true,
            begun: Vec::new(),
        }
    }

    // One piece of the input. Only the first Enter or Ctrl-C counts: the rest of the piece is dropped.
    fn take(&mut self, piece: &[u8]) -> Option<End> {
        // Bytes that only continue a character, before any other byte, are the rest of one that was cut after the Enter of
        // the question before: they are dropped with it.
        let skip = if self.fresh {
            piece.iter().take_while(|byte| **byte & 0xc0 == 0x80).count()
        } else {
            0
        };
        let piece = piece.get(skip..).filter(|piece| !piece.is_empty())?;
        self.fresh = false;
        self.begun.extend_from_slice(piece);
        let bytes = Cleared::new(std::mem::take(&mut self.begun));
        let mut rest: &[u8] = &bytes;
        while !rest.is_empty() {
            let (good, bad) = match std::str::from_utf8(rest) {
                Ok(text) => (text, 0),
                Err(error) => {
                    let (good, after) = rest.split_at(error.valid_up_to());
                    // No length: the character goes on in the next piece.
                    let bad = error.error_len().unwrap_or_else(|| {
                        self.begun = after.to_vec();
                        after.len()
                    });
                    (std::str::from_utf8(good).unwrap_or_default(), bad)
                }
            };
            if let Some(end) = good.chars().find_map(|c| self.key(c)) {
                return Some(end);
            }
            if bad > 0 && self.begun.is_empty() {
                self.key(char::REPLACEMENT_CHARACTER);
            }
            rest = rest.get(good.len() + bad..).unwrap_or_default();
        }
        None
    }

    fn key(&mut self, c: char) -> Option<End> {
        // Enter and Ctrl-C always count, also inside an escape sequence.
        match c {
            '\r' | '\n' => return Some(End::Enter),
            CTRL_C => return Some(End::CtrlC),
            _ => {}
        }
        match (self.escape, c) {
            (Escape::Started, '[') => {
                self.escape = Escape::Bracket;
                return None;
            }
            (Escape::Started, 'O') => {
                self.escape = Escape::Letter;
                return None;
            }
            (Escape::Bracket, c) if !('@'..='~').contains(&c) => return None,
            (Escape::Bracket | Escape::Letter, _) => {
                self.escape = Escape::No;
                return None;
            }
            (Escape::Started | Escape::No, _) => self.escape = Escape::No,
        }
        match c {
            ESC => self.escape = Escape::Started,
            '\u{7f}' | '\u{8}' if self.over => {}
            // What was taken away still counts towards the limit.
            '\u{7f}' | '\u{8}' => drop(self.text.pop()),
            '\0'..' ' | '\u{80}'..='\u{9f}' => {}
            _ if self.over => {}
            c => {
                self.bytes += c.len_utf8();
                self.over = self.bytes > self.max_bytes;
                if self.over {
                    self.forget();
                } else {
                    self.text.push(c);
                }
            }
        }
        None
    }

    fn forget(&mut self) {
        drop(Cleared::from(std::mem::take(&mut self.text)));
        drop(Cleared::new(std::mem::take(&mut self.begun)));
    }
}

impl Drop for Typing {
    fn drop(&mut self) {
        self.forget();
    }
}

// The scope of `ctrl_c_cancels`.
struct Scope {
    stop: Option<Stop>,
    before_block: Option<Call>,
    // `tell_before_block` called it.
    told: AtomicBool,
    // While its work runs.
    active: AtomicBool,
}

impl Scope {
    fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    fn is_stopped(&self) -> bool {
        self.is_active() && self.stop.as_ref().is_some_and(|stop| *stop.borrow())
    }
}

tokio::task_local! {
    // It follows the calls of the work itself, not a task that it spawns: that takes `spawn_within`.
    static SCOPE: Arc<Scope>;
}

// Ends at the stop of the scope, which counts only while its work runs.
async fn scope_stopped(scope: Option<&Arc<Scope>>) {
    if let Some((scope, stop)) = scope.and_then(|scope| Some((scope, scope.stop.clone()?))) {
        stopped(stop).await;
        if scope.is_active() {
            return;
        }
    }
    std::future::pending().await
}

fn live_scope() -> Option<Arc<Scope>> {
    SCOPE.try_with(Arc::clone).ok().filter(|scope| scope.is_active())
}

/// `tokio::spawn` that takes the scope of `ctrl_c_cancels` of the caller into the task, as the AsyncLocalStorage of Node
/// follows the work that is begun inside it. The scope still ends with its own work. Without a scope, a plain spawn.
pub fn spawn_within<F>(work: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    match SCOPE.try_with(Arc::clone) {
        Ok(scope) => tokio::spawn(SCOPE.scope(scope, work)),
        Err(_) => tokio::spawn(work),
    }
}

/// Runs `work` in a scope of `ctrl_c_cancels` made of `stop` and `before_block`: `Terminal` does that, and so does a
/// terminal that asks its questions itself (the screen), so that there is one scope for both. It counts while `work`
/// runs.
pub fn within_cancel_scope<'a>(stop: Option<Stop>, before_block: Option<Call>, work: Boxed<'a, ()>) -> Boxed<'a, ()> {
    // The scope ends with its work, also with one that is dropped.
    struct Ends(Arc<Scope>);
    impl Drop for Ends {
        fn drop(&mut self) {
            self.0.active.store(false, Ordering::SeqCst);
        }
    }
    Box::pin(async move {
        let scope = Arc::new(Scope {
            stop,
            before_block,
            told: AtomicBool::new(false),
            active: AtomicBool::new(true),
        });
        let _ends = Ends(scope.clone());
        SCOPE.scope(scope, work).await;
    })
}

/// The live scope of the caller: None outside one, and once its work is over.
pub fn cancel_scope() -> Option<CancelScope> {
    live_scope().map(CancelScope)
}

/// What a terminal that asks its questions itself reads of the scope.
#[derive(Clone)]
pub struct CancelScope(Arc<Scope>);

impl CancelScope {
    /// The stop of the scope: it ends a question of its work.
    pub fn stop(&self) -> Option<Stop> {
        self.0.stop.clone()
    }

    /// Calls `before_block` of the scope, the first time only.
    pub fn tell_before_block(&self) {
        if !self.0.told.swap(true, Ordering::SeqCst)
            && let Some(before_block) = &self.0.before_block
        {
            before_block();
        }
    }
}

fn quiet(scope: Option<&Arc<Scope>>) -> bool {
    scope.is_some_and(|scope| scope.is_active())
}

/// The terminal of one process. Every question is asked in a turn, one after the other, so that raw mode has one owner.
///
/// A block of hidden questions (`exclusive(true)`), such as the tries of a passphrase, owns raw mode from its first
/// question to its end: nothing typed between two questions, or after the last one, is ever echoed. Such text is read
/// first by the next question, and a Ctrl-C in it acts as one typed there. At the end of the block, a Ctrl-C typed after
/// the last question stops the process as one in a question does, and the rest is dropped.
///
/// A turn that is dropped, also in the middle of a question, gives the terminal back as its end does. A stop ends a block
/// at once: the terminal is given back and the turn is free, while the work of the block may go on to its end.
pub struct Terminal {
    console: Arc<dyn Console>,
    turn: Arc<tokio::sync::Mutex<()>>,
    stop: watch::Sender<bool>,
    line: Arc<PromptLine>,
}

// The line of the screen that a prompt began. One question is open at a time, so one state serves them all.
struct PromptLine {
    console: Arc<dyn Console>,
    state: Mutex<LineState>,
}

#[derive(Default)]
struct LineState {
    // A prompt was written and its line has not ended.
    open: bool,
    // `stop` ended the line: the question does not end it again.
    ended: bool,
}

impl PromptLine {
    // Nothing is written after a stop. `stop` turns before `end_now` takes the lock, so it is seen here, or `end_now`
    // comes after the prompt and ends its line.
    fn prompt(&self, text: &str, stop: &watch::Sender<bool>) {
        let mut state = lock(&self.state);
        if *stop.borrow() {
            // As a line that `stop` ended: the question does not end it.
            *state = LineState {
                open: false,
                ended: true,
            };
            return;
        }
        self.console.write(text);
        *state = LineState {
            open: true,
            ended: false,
        };
    }

    // At the end of a question, also of one that never wrote its prompt.
    fn end(&self) {
        let mut state = lock(&self.state);
        state.open = false;
        if !std::mem::take(&mut state.ended) {
            self.console.write("\n");
        }
    }

    // At a stop, before the task of the question runs: what is said next is not behind the prompt.
    fn end_now(&self) {
        let mut state = lock(&self.state);
        if std::mem::take(&mut state.open) {
            self.console.write("\n");
            state.ended = true;
        }
    }
}

impl Terminal {
    /// The terminal of this process: it reads standard input and writes on standard error. `interrupt` is what a Ctrl-C at
    /// a question does to the program, as SIGINT would: raw mode keeps the terminal from sending it. It is called once raw
    /// mode is off. A question also ends at SIGTERM and SIGHUP.
    pub fn new(interrupt: Call) -> Self {
        Self::with(Arc::new(own::Own::new(interrupt)))
    }

    /// A terminal on other streams.
    pub fn with(console: Arc<dyn Console>) -> Self {
        Terminal {
            line: Arc::new(PromptLine {
                console: console.clone(),
                state: Mutex::default(),
            }),
            console,
            turn: Arc::default(),
            stop: watch::Sender::new(false),
        }
    }

    // Takes the input and raw mode.
    fn take(&self, line: bool) -> Taken {
        let raw = self.console.raw().ok();
        // Without raw mode nothing is read: what is typed would be shown.
        let keys = raw.as_ref().and_then(|_| self.console.keys().ok());
        Taken {
            console: self.console.clone(),
            raw,
            keys,
            line: line.then(|| self.line.clone()),
            interrupt: false,
        }
    }

    // Reads one answer. The caller writes the new line and takes raw mode back.
    async fn read(
        &self,
        keys: &mut dyn Keys,
        prompt: &str,
        stop: Option<Stop>,
        scope: Option<&Arc<Scope>>,
    ) -> (End, Typed) {
        // Before the prompt, so that a signal at the first moment is heard.
        let mut hung_up = self.console.hung_up();
        self.line.prompt(prompt, &self.stop);
        let mut typing = Typing::new(MAX_TYPED_BYTES);
        let mut stops = Box::pin(async {
            tokio::select! {
                () = stopped(self.stop.subscribe()) => {}
                () = maybe(stop) => {}
                () = scope_stopped(scope) => {}
            }
        });
        let end = loop {
            let piece = tokio::select! {
                biased;
                () = &mut stops => break End::Quiet,
                () = &mut hung_up => break End::Quiet,
                piece = keys.next() => piece,
            };
            // An input that fails is one that ended.
            let Some(piece) = piece.ok().filter(|piece| !piece.is_empty()) else {
                break End::Quiet;
            };
            if let Some(end) = typing.take(&piece) {
                break end;
            }
        };
        let answer = match end {
            End::Enter if typing.over => Typed::TooLong,
            End::Enter => Typed::Text(std::mem::take(&mut typing.text)),
            End::CtrlC | End::Quiet => Typed::Cancelled,
        };
        (end, answer)
    }

    fn is_ended(&self, scope: Option<&Arc<Scope>>) -> bool {
        *self.stop.borrow() || scope.is_some_and(|scope| scope.is_stopped())
    }
}

async fn maybe(stop: Option<Stop>) {
    match stop {
        Some(stop) => stopped(stop).await,
        None => std::future::pending().await,
    }
}

// The input and raw mode while a question or a block has them. Its drop gives them back and tells the process of a
// Ctrl-C.
struct Taken {
    console: Arc<dyn Console>,
    raw: Option<Box<dyn Any + Send>>,
    keys: Option<Box<dyn Keys>>,
    // A question on its own ends its line once raw mode is off.
    line: Option<Arc<PromptLine>>,
    interrupt: bool,
}

impl Taken {
    // The reader ends before raw mode does: it must not be in a read that then waits for a whole line. True when a Ctrl-C
    // was typed that no question read.
    fn release(&mut self) -> bool {
        let left = self.keys.take().map(|mut keys| keys.end()).unwrap_or_default();
        drop(self.raw.take());
        left.iter().any(|piece| piece.contains(&3))
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        self.release();
        if let Some(line) = &self.line {
            line.end();
        }
        // Only now, so that a program that ends at once never leaves the terminal raw.
        if self.interrupt {
            self.console.interrupt();
        }
    }
}

// Ends the line of a question of a block, also of one that is dropped.
struct Line<'a>(&'a PromptLine);

impl Drop for Line<'_> {
    fn drop(&mut self) {
        self.0.end();
    }
}

// The turn, and what a hidden block took at its first question.
#[derive(Default)]
struct Held {
    // It lies here while no question is open.
    taken: Option<Taken>,
    asking: bool,
    turn: Option<OwnedMutexGuard<()>>,
    // A stop ended the block.
    done: bool,
}

impl Held {
    // Gives the terminal back and then the turn, so that the next one finds it free.
    fn give_up(&mut self) {
        self.done = true;
        drop(self.taken.take());
        drop(self.turn.take());
    }
}

// A block during one question: what it took goes back, also when the question is dropped. After a stop it is given
// back to the terminal at once, and the turn with it.
struct Open<'a> {
    stop: (&'a Terminal, Option<&'a Arc<Scope>>),
    held: &'a Mutex<Held>,
    taken: Option<Taken>,
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        let mut held = lock(self.held);
        held.asking = false;
        held.taken = self.taken.take();
        if held.done || self.stop.0.is_ended(self.stop.1) {
            held.give_up();
        }
    }
}

struct TerminalTurn<'a> {
    terminal: &'a Terminal,
    hidden: bool,
    scope: Option<Arc<Scope>>,
    // A block took the input.
    started: bool,
    held: Arc<Mutex<Held>>,
    // Of a hidden block: ends it at a stop, while the work goes on without a question.
    watcher: Option<tokio::task::JoinHandle<()>>,
}

impl Turn for TerminalTurn<'_> {
    fn ask<'a>(&'a mut self, prompt: &'a str, stop: Option<Stop>) -> Boxed<'a, Typed> {
        Box::pin(async move {
            let terminal = self.terminal;
            let scope = live_scope();
            let own_stop = stop.as_ref().is_some_and(|stop| *stop.borrow());
            if own_stop || self.ended() || terminal.is_ended(scope.as_ref()) {
                return Typed::Cancelled;
            }
            if !self.hidden {
                let mut taken = terminal.take(true);
                let Some(keys) = &mut taken.keys else {
                    return Typed::Cancelled;
                };
                let (end, answer) = terminal.read(&mut **keys, prompt, stop, scope.as_ref()).await;
                taken.interrupt = end == End::CtrlC && !quiet(scope.as_ref());
                return answer;
            }
            {
                let mut held = lock(&self.held);
                if held.done {
                    return Typed::Cancelled;
                }
                held.asking = true;
            }
            let mut open = Open {
                stop: (terminal, self.scope.as_ref()),
                held: &self.held,
                taken: None,
            };
            if self.started {
                open.taken = lock(&self.held).taken.take();
            } else {
                if let Some(before) = scope.as_ref().and_then(|scope| scope.before_block.as_ref()) {
                    before();
                }
                open.taken = Some(terminal.take(false));
                self.started = true;
            }
            // None after a stop, or where raw mode could not be set.
            let Some(keys) = open.taken.as_mut().and_then(|taken| taken.keys.as_mut()) else {
                return Typed::Cancelled;
            };
            let line = Line(&terminal.line);
            let (end, answer) = terminal.read(&mut **keys, prompt, stop, scope.as_ref()).await;
            drop(line);
            // The process is told at the end of the block, once raw mode is off.
            let heard = end == End::CtrlC && !quiet(scope.as_ref());
            open.taken.iter_mut().for_each(|taken| taken.interrupt |= heard);
            answer
        })
    }

    fn note(&mut self, text: &str) {
        if !(self.hidden && self.ended()) {
            self.terminal.note(text);
        }
    }

    fn ended(&self) -> bool {
        lock(&self.held).done || self.terminal.is_ended(self.scope.as_ref())
    }
}

impl Drop for TerminalTurn<'_> {
    fn drop(&mut self) {
        // A stop wins over a Ctrl-C that no question read; inside a scope that one cancels nothing, as no question is open.
        let heard = !self.ended() && !quiet(self.scope.as_ref());
        if let Some(watcher) = &self.watcher {
            watcher.abort();
        }
        let mut held = lock(&self.held);
        if let Some(mut taken) = held.taken.take() {
            taken.interrupt |= taken.release() && heard;
        }
        // Now, not when the watcher is gone.
        held.turn = None;
    }
}

impl Exclusive for Terminal {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        Box::pin(async move {
            let (waited, _turn) = match self.turn.try_lock() {
                Ok(turn) => (false, turn),
                Err(_) => (true, self.turn.lock().await),
            };
            work(waited);
        })
    }
}

impl OwnerTerminal for Terminal {
    fn can_ask(&self) -> bool {
        self.console.is_terminal()
    }

    fn exclusive(&self, hidden: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        Box::pin(async move {
            let held = Arc::new(Mutex::new(Held {
                turn: Some(self.turn.clone().lock_owned().await),
                ..Held::default()
            }));
            let scope = live_scope();
            let watcher = hidden.then(|| {
                let (stop, own, watched) = (self.stop.subscribe(), scope.clone(), held.clone());
                tokio::spawn(async move {
                    tokio::select! {
                        () = stopped(stop) => {}
                        () = scope_stopped(own.as_ref()) => {}
                    }
                    // A question that is open ends on the same stop, and gives all back when it does.
                    let mut held = lock(&watched);
                    held.done = true;
                    if !held.asking {
                        held.give_up();
                    }
                })
            });
            Box::new(TerminalTurn {
                terminal: self,
                hidden,
                scope,
                started: false,
                held,
                watcher,
            }) as Box<dyn Turn + '_>
        })
    }

    fn note(&self, text: &str) {
        self.console.write(&format!("{text}\n"));
    }

    fn ctrl_c_cancels<'a>(
        &'a self,
        stop: Option<Stop>,
        before_block: Option<Call>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        within_cancel_scope(stop, before_block, work)
    }

    fn stop(&self) {
        self.stop.send_replace(true);
        self.line.end_now();
    }

    fn stopped(&self) -> bool {
        *self.stop.borrow()
    }
}
