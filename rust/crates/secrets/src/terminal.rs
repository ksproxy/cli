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
use tokio::sync::watch;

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
    // It follows the calls of the work itself, not a task that it spawns.
    static SCOPE: Arc<Scope>;
}

fn live_scope() -> Option<Arc<Scope>> {
    SCOPE.try_with(Arc::clone).ok().filter(|scope| scope.is_active())
}

fn quiet(scope: Option<&Arc<Scope>>) -> bool {
    scope.is_some_and(|scope| scope.is_active())
}

#[derive(Clone)]
struct Lender {
    stop: Call,
    again: Call,
}

/// The terminal of one process. Every question is asked in a turn, one after the other, so that raw mode has one owner.
///
/// A block of hidden questions (`exclusive(true)`), such as the tries of a passphrase, owns raw mode from its first
/// question to its end: nothing typed between two questions, or after the last one, is ever echoed. Such text is read
/// first by the next question, and a Ctrl-C in it acts as one typed there. At the end of the block, a Ctrl-C typed after
/// the last question stops the process as one in a question does, and the rest is dropped.
///
/// A turn that is dropped, also in the middle of a question, gives the terminal back as its end does.
pub struct Terminal {
    console: Arc<dyn Console>,
    turn: tokio::sync::Mutex<()>,
    stop: watch::Sender<bool>,
    lender: Mutex<Option<Lender>>,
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
            console,
            turn: tokio::sync::Mutex::default(),
            stop: watch::Sender::new(false),
            lender: Mutex::default(),
        }
    }

    // Takes the input and raw mode: the lender is told first.
    fn take(&self, line: bool) -> Taken<'_> {
        let holder = lock(&self.lender).clone();
        if let Some(holder) = &holder {
            (holder.stop)();
        }
        let raw = self.console.raw().ok();
        // Without raw mode nothing is read: what is typed would be shown.
        let keys = raw.as_ref().and_then(|_| self.console.keys().ok());
        Taken {
            console: &*self.console,
            raw,
            keys,
            holder,
            line,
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
        self.console.write(prompt);
        let mut typing = Typing::new(MAX_TYPED_BYTES);
        let scope_stop = scope.and_then(|scope| scope.stop.clone());
        let mut stops = Box::pin(async {
            tokio::select! {
                () = stopped(self.stop.subscribe()) => {}
                () = maybe(stop) => {}
                // A stop of the scope counts only while its work runs.
                () = maybe(scope_stop.filter(|_| quiet(scope))) => {}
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

// The input and raw mode while a question or a block has them. Its drop gives them back, tells the process of a Ctrl-C,
// and then the lender.
struct Taken<'a> {
    console: &'a dyn Console,
    raw: Option<Box<dyn Any + Send>>,
    keys: Option<Box<dyn Keys>>,
    holder: Option<Lender>,
    // A question on its own ends its line once raw mode is off.
    line: bool,
    interrupt: bool,
}

impl Taken<'_> {
    // The reader ends before raw mode does: it must not be in a read that then waits for a whole line. True when a Ctrl-C
    // was typed that no question read.
    fn release(&mut self) -> bool {
        let left = self.keys.take().map(|mut keys| keys.end()).unwrap_or_default();
        drop(self.raw.take());
        left.iter().any(|piece| piece.contains(&3))
    }
}

impl Drop for Taken<'_> {
    fn drop(&mut self) {
        self.release();
        if self.line {
            self.console.write("\n");
        }
        // Only now, so that a program that ends at once never leaves the terminal raw.
        if self.interrupt {
            self.console.interrupt();
        }
        if let Some(holder) = &self.holder {
            (holder.again)();
        }
    }
}

// Ends the line of a question of a block, also of one that is dropped.
struct Line<'a>(&'a dyn Console);

impl Drop for Line<'_> {
    fn drop(&mut self) {
        self.0.write("\n");
    }
}

struct TerminalTurn<'a> {
    terminal: &'a Terminal,
    hidden: bool,
    scope: Option<Arc<Scope>>,
    // What a block took at its first question.
    block: Option<Taken<'a>>,
    // The last to go: the next turn begins once the terminal was given back.
    _held: tokio::sync::MutexGuard<'a, ()>,
}

impl Turn for TerminalTurn<'_> {
    fn ask<'a>(&'a mut self, prompt: &'a str, stop: Option<Stop>) -> Boxed<'a, Typed> {
        Box::pin(async move {
            let terminal = self.terminal;
            let scope = live_scope();
            let own_stop = stop.as_ref().is_some_and(|stop| *stop.borrow());
            // A question that takes no input gives nothing to lend back.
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
            let block = match &mut self.block {
                Some(block) => block,
                empty => {
                    if let Some(before) = scope.as_ref().and_then(|scope| scope.before_block.as_ref()) {
                        before();
                    }
                    empty.insert(terminal.take(false))
                }
            };
            let Some(keys) = &mut block.keys else {
                return Typed::Cancelled;
            };
            let line = Line(&*terminal.console);
            let (end, answer) = terminal.read(&mut **keys, prompt, stop, scope.as_ref()).await;
            drop(line);
            // The process is told at the end of the block, once raw mode is off.
            block.interrupt |= end == End::CtrlC && !quiet(scope.as_ref());
            answer
        })
    }

    fn note(&mut self, text: &str) {
        if !(self.hidden && self.ended()) {
            self.terminal.note(text);
        }
    }

    fn ended(&self) -> bool {
        self.terminal.is_ended(self.scope.as_ref())
    }
}

impl Drop for TerminalTurn<'_> {
    fn drop(&mut self) {
        // A stop wins over a Ctrl-C that no question read; inside a scope that one cancels nothing, as no question is open.
        let heard = !self.ended() && !quiet(self.scope.as_ref());
        if let Some(mut block) = self.block.take() {
            block.interrupt |= block.release() && heard;
        }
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
            let held = self.turn.lock().await;
            Box::new(TerminalTurn {
                terminal: self,
                hidden,
                scope: live_scope(),
                block: None,
                _held: held,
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
                active: AtomicBool::new(true),
            });
            let _ends = Ends(scope.clone());
            SCOPE.scope(scope, work).await;
        })
    }

    fn lend_input(&self, stop: Call, again: Call) {
        *lock(&self.lender) = Some(Lender { stop, again });
    }

    fn stop(&self) {
        self.stop.send_replace(true);
    }

    fn stopped(&self) -> bool {
        *self.stop.borrow()
    }
}
