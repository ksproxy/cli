//! src/start-screen/term.js: the full screen of `start -i` on one terminal. It does no waiting: the caller reads the
//! input and the signals, and tells it the time.

use std::any::Any;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use ksp_base::text::sanitize_for_terminal;
use ksp_secrets::terminal::{Console, Keys};
use ksp_start::io::Stream;
use ksp_start::signals::Signal;

use crate::keys::{self, ESC_WAIT_MS, Hidden, Pressed, flush_keys, read_keys};
use crate::places::sign_places;
use crate::view::Size;

/// A draw writes at most once in this time: at most ten times a second.
pub const DRAW_PACE: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    New,
    Full,
    Closed,
}

/// Why the screen ended on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    InputEnded,
    /// A read or a write of the terminal failed, with the error.
    Failed(String),
    /// SIGTERM or SIGHUP.
    Signal(Signal),
}

const CSI: &str = "\u{1b}[";
// The modes of the full screen: the cursor hidden, automatic wrapping off, bracketed paste on.
const FULL_MODES: &str = "\u{1b}[?25l\u{1b}[?7l\u{1b}[?2004h";
const ENTER_FULL: &str = "\u{1b}[?1049h\u{1b}[?25l\u{1b}[?7l\u{1b}[?2004h";
// Bracketed paste alone, on and off: the page on the normal screen keeps it, so that a paste there is not typed keys.
const PASTE_ON: &str = "\u{1b}[?2004h";
const PASTE_OFF: &str = "\u{1b}[?2004l";
// The normal screen again: colours reset, bracketed paste off, wrapping on, the cursor shown, the normal screen.
const LEAVE_FULL: &str = "\u{1b}[0m\u{1b}[?2004l\u{1b}[?7h\u{1b}[?25h\u{1b}[?1049l";
// The only codes that a row may hold: the reset, dim, reverse video, the three colours of a status and the two of a key
// of the keys bar. Any other CSI is dropped whole.
const CODES: [&str; 8] = ["0", "2", "7", "31", "32", "33", "1;36", "1;31"];
const EMOJI_FORM: char = '\u{fe0f}';

// The CSI sequence that the text starts with: ESC [, parameters, intermediates and a final sign.
fn code_at(text: &str) -> Option<&str> {
    let rest = text.strip_prefix(CSI)?;
    let rest = rest.trim_start_matches(|sign| ('0'..='?').contains(&sign));
    let rest = rest.trim_start_matches(|sign| (' '..='/').contains(&sign));
    let last = rest.chars().next().filter(|sign| ('@'..='~').contains(sign))?;
    text.get(..text.len() - rest.len() + last.len_utf8())
}

/// One row as it is written: at most `columns` places, the codes of the list kept and taking no place, every other code
/// dropped, every other sign that a terminal does not show as it is written out, so that no text can move the cursor or
/// write over the next row. The last net only: a producer cleans every untrusted text first.
pub fn fit_row(line: &str, columns: usize) -> String {
    let mut row = String::new();
    let mut places = 0;
    let mut rest = line;
    loop {
        let found = rest
            .match_indices(CSI)
            .find_map(|(at, _)| code_at(rest.get(at..)?).map(|code| (at, code)));
        let at = found.map_or(rest.len(), |(at, _)| at);
        for sign in sanitize_for_terminal(rest.get(..at).unwrap_or_default()).chars() {
            places += if sign == EMOJI_FORM { 1 } else { sign_places(sign) };
            if places > columns {
                return row;
            }
            row.push(sign);
        }
        let Some((at, code)) = found else {
            return row;
        };
        let name = code.strip_prefix(CSI).and_then(|code| code.strip_suffix('m'));
        if name.is_some_and(|name| CODES.contains(&name)) {
            row += code;
        }
        rest = rest.get(at + code.len()..).unwrap_or_default();
    }
}

fn size_or(value: Option<u64>, fallback: usize) -> usize {
    value
        .and_then(|value| usize::try_from(value).ok())
        .filter(|value| *value > 0)
        .unwrap_or(fallback)
}

// The text of the bytes so far, as StringDecoder of Node: a sign that is not whole yet waits in `held`.
fn decode(held: &mut Vec<u8>, bytes: &[u8]) -> Hidden {
    held.extend_from_slice(bytes);
    // A byte that is no part of a sign becomes a sign of three.
    let mut text = Hidden::with_room(3 * held.len());
    let mut done = 0;
    while let Some(rest) = held.get(done..).filter(|rest| !rest.is_empty()) {
        match std::str::from_utf8(rest) {
            Ok(good) => {
                text.push_str(good);
                done = held.len();
            }
            Err(error) => {
                let (good, _) = rest.split_at(error.valid_up_to());
                text.push_str(&String::from_utf8_lossy(good));
                done += good.len();
                let Some(bad) = error.error_len() else {
                    break;
                };
                text.push('\u{fffd}');
                done += bad;
            }
        }
    }
    // What was typed may be a secret.
    held.copy_within(done.., 0);
    let left = held.len() - done;
    held.get_mut(left..).unwrap_or_default().fill(0);
    held.truncate(left);
    text
}

/// The full screen on one terminal. **Drop** gives the terminal back.
pub struct Term {
    output: Arc<dyn Stream>,
    console: Arc<dyn Console>,
    phase: Phase,
    latest: Vec<String>,
    // What stands on each row of the terminal.
    drawn: Vec<Option<String>>,
    last_paint: Option<Duration>,
    draw_due: Option<Duration>,
    esc_due: Option<Duration>,
    keys: keys::State,
    held: Vec<u8>,
    full_on: bool,
    // Whether the plain lines of `page` show instead of the full screen.
    paged: bool,
    // Raw mode, which ends when this is dropped.
    raw: Option<Box<dyn Any + Send>>,
    end: Option<End>,
}

impl Term {
    pub fn new(output: Arc<dyn Stream>, console: Arc<dyn Console>) -> Term {
        Term {
            output,
            console,
            phase: Phase::New,
            latest: Vec::new(),
            drawn: Vec::new(),
            last_paint: None,
            draw_due: None,
            esc_due: None,
            keys: keys::State::default(),
            held: Vec::new(),
            full_on: false,
            paged: false,
            raw: None,
            end: None,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn size(&self) -> Size {
        Size {
            columns: size_or(self.output.columns(), 80),
            rows: size_or(self.output.rows(), 24),
        }
    }

    /// Why the screen ended on its own, once.
    pub fn take_end(&mut self) -> Option<End> {
        self.end.take()
    }

    // The screen ends on its own: it closes first, then the caller is told why.
    fn finish(&mut self, why: End) {
        if self.phase == Phase::Full {
            self.close();
            self.end = Some(why);
        }
    }

    // A step of the screen itself: a failure of it, such as a write to a terminal that is gone, ends the screen.
    fn safely(&mut self, step: io::Result<()>) {
        if let Err(error) = step {
            self.finish(End::Failed(error.to_string()));
        }
    }

    /// Takes the terminal: the full screen, raw mode, and the reader of the input, which the caller reads and drops at
    /// the end.
    pub fn open(&mut self) -> io::Result<Box<dyn Keys>> {
        if self.phase != Phase::New {
            return Err(io::Error::other("the screen was opened before"));
        }
        self.phase = Phase::Full;
        self.full_on = true;
        let taken = self.output.write(ENTER_FULL).and_then(|()| {
            self.raw = Some(self.console.raw()?);
            self.console.keys()
        });
        if taken.is_err() {
            self.close();
        }
        taken
    }

    fn paint(&mut self, now: Duration) {
        self.last_paint = Some(now);
        let Size { columns, rows } = self.size();
        let mut out = String::new();
        if self.drawn.len() < rows {
            self.drawn.resize(rows, None);
        }
        for (row, drawn) in self.drawn.iter_mut().enumerate().take(rows) {
            let text = fit_row(self.latest.get(row).map_or("", String::as_str), columns);
            if drawn.as_deref() == Some(&*text) {
                continue;
            }
            out += &format!("{CSI}{};1H{CSI}0m{CSI}K{text}", row + 1);
            *drawn = Some(text);
        }
        if !out.is_empty() {
            out += "\u{1b}[0m";
            let written = self.output.write(&out);
            self.safely(written);
        }
    }

    // Draws the latest rows, now or when the pace allows.
    fn repaint(&mut self, now: Duration) {
        if self.phase != Phase::Full || !self.full_on || self.draw_due.is_some() {
            return;
        }
        match self.last_paint.map(|last| last + DRAW_PACE) {
            Some(due) if due > now => self.draw_due = Some(due),
            _ => self.paint(now),
        }
    }

    /// The rows to show.
    pub fn draw(&mut self, lines: Vec<String>, now: Duration) {
        self.latest = lines;
        self.repaint(now);
    }

    /// Plain lines on the normal screen, which the terminal wraps itself, so that a long one is copied whole. The full
    /// screen is left for them and nothing is painted until `back`, but the keys still come.
    pub fn page(&mut self, lines: &[String]) {
        if self.phase != Phase::Full {
            return;
        }
        if self.full_on {
            self.draw_due = None;
            if let Err(error) = self.output.write(&format!("{LEAVE_FULL}{PASTE_ON}")) {
                return self.finish(End::Failed(error.to_string()));
            }
            self.full_on = false;
            self.paged = true;
        }
        let whole: Vec<String> = lines.iter().map(|line| fit_row(line, usize::MAX)).collect();
        let written = self.output.write(&format!("{}\n", whole.join("\n")));
        self.safely(written);
    }

    pub fn back(&mut self, now: Duration) {
        if self.phase != Phase::Full || self.full_on {
            return;
        }
        self.full_on = true;
        self.paged = false;
        if let Err(error) = self.output.write(ENTER_FULL) {
            return self.finish(End::Failed(error.to_string()));
        }
        self.drawn.clear();
        self.repaint(now);
    }

    /// Gives the terminal back: the full screen and raw mode, each step on its own.
    pub fn close(&mut self) {
        if self.phase == Phase::Closed {
            return;
        }
        self.phase = Phase::Closed;
        self.draw_due = None;
        self.esc_due = None;
        // A write that fails here is to a terminal that is gone.
        if std::mem::take(&mut self.full_on) {
            self.output.write(LEAVE_FULL).ok();
        }
        if std::mem::take(&mut self.paged) {
            self.output.write(PASTE_OFF).ok();
        }
        self.raw = None;
        self.keys = keys::State::default();
        self.held.clear();
    }

    /// The keys of one piece of the input; an empty piece is its end.
    pub fn input(&mut self, bytes: &[u8], now: Duration) -> Pressed {
        if self.phase != Phase::Full {
            return Pressed::default();
        }
        if bytes.is_empty() {
            self.finish(End::InputEnded);
            return Pressed::default();
        }
        let (keys, state) = read_keys(&decode(&mut self.held, bytes), &self.keys);
        self.keys = state;
        self.esc_due = (!self.keys.pending.is_empty()).then(|| now + Duration::from_millis(ESC_WAIT_MS));
        keys
    }

    /// The input failed.
    pub fn input_failed(&mut self, error: &io::Error) {
        self.finish(End::Failed(error.to_string()));
    }

    /// A signal of the process. SIGINT is the caller's.
    pub fn signal(&mut self, signal: Signal, now: Duration) {
        if self.phase != Phase::Full {
            return;
        }
        match signal {
            Signal::Interrupt => {}
            Signal::Terminate | Signal::HangUp => self.finish(End::Signal(signal)),
            Signal::Resize => {
                self.drawn.clear();
                self.repaint(now);
            }
            // The process goes on after a stop: the shell may have changed the terminal meanwhile, so the modes are
            // written again and every row is painted again.
            Signal::Continue => {
                if let Err(error) = self.again() {
                    return self.finish(End::Failed(error.to_string()));
                }
                self.drawn.clear();
                if self.full_on {
                    self.paint(now);
                }
            }
        }
    }

    // The modes and raw mode, set once more.
    fn again(&mut self) -> io::Result<()> {
        if self.full_on {
            self.output.write(FULL_MODES)?;
        }
        if self.paged {
            self.output.write(PASTE_ON)?;
        }
        self.raw = None;
        self.raw = Some(self.console.raw()?);
        Ok(())
    }

    /// When `timers` must be called next, or None.
    pub fn next_timer(&self) -> Option<Duration> {
        [self.draw_due, self.esc_due].into_iter().flatten().min()
    }

    /// Runs what is due; the keys that a wait for a next sign gives.
    pub fn timers(&mut self, now: Duration) -> Pressed {
        if self.draw_due.is_some_and(|due| due <= now) {
            self.draw_due = None;
            self.paint(now);
        }
        if self.esc_due.is_none_or(|due| due > now) {
            return Pressed::default();
        }
        self.esc_due = None;
        let (keys, state) = flush_keys(&self.keys);
        self.keys = state;
        keys
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests;
