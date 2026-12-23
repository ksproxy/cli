//! src/select.js: the picker of `ksproxy start`, on a terminal with keys and without one with numbers.

#![allow(unsafe_code)]

use ksp_base::js;
use ksp_base::started::{Claim, RawMode};
use ksp_base::traits::{Boxed, Stop};
use std::any::Any;
use std::collections::BTreeSet;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, RawFd};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::{mpsc, watch};

const HIDE_CURSOR: &str = "\u{1b}[?25l";
const SHOW_CURSOR: &str = "\u{1b}[?25h";

/// What the picker knows between two keys.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct State {
    pub cursor: usize,
    pub selected: Vec<usize>,
    pub count: usize,
    pub done: bool,
    pub cancelled: bool,
}

/// One line of the picker.
pub struct Item {
    pub label: String,
    pub hint: Option<String>,
}

/// The terminal of the picker: its width, and raw mode for as long as the guard lives.
pub trait Screen: Send + Sync {
    fn columns(&self) -> Option<usize>;
    fn raw(&self) -> io::Result<Box<dyn Any + Send>>;
}

/// Where the pieces of the input come from. The picker pulls: it asks for a piece only when it takes it, so that what is
/// behind the piece that ends the picker stays with the source.
pub trait Source: Send {
    /// The next piece, None at the end of the input. Cancel safe: a future dropped before it is ready has taken nothing.
    fn next(&mut self) -> Boxed<'_, Option<io::Result<Vec<u8>>>>;
}

impl Source for mpsc::Receiver<io::Result<Vec<u8>>> {
    fn next(&mut self) -> Boxed<'_, Option<io::Result<Vec<u8>>>> {
        Box::pin(self.recv())
    }
}

/// The pieces of the input as they come; the end of them is the end of the input. Its drop drops the source.
pub struct Chunks {
    source: Option<Box<dyn Source>>,
}

// Standard input, read by a thread of its own: one piece for each that is asked for, so that nothing is read ahead of
// the picker and taken from the next question. Its drop ends the thread and waits for it: after that nothing reads.
struct Reader {
    // Taken by the drop, which ends the thread.
    running: Option<Running>,
    receive: mpsc::Receiver<io::Result<Vec<u8>>>,
    asked: bool,
}

struct Running {
    ask: std::sync::mpsc::Sender<()>,
    // A byte in this pipe ends a wait for the input.
    wake: io::PipeWriter,
    thread: std::thread::JoinHandle<()>,
}

impl Source for Reader {
    // Cancel safe: a piece that was asked for is asked for once, and waits in the channel.
    fn next(&mut self) -> Boxed<'_, Option<io::Result<Vec<u8>>>> {
        Box::pin(async {
            if let Some(running) = &self.running
                && !self.asked
            {
                self.asked = running.ask.send(()).is_ok();
            }
            let chunk = self.receive.recv().await;
            self.asked = false;
            chunk
        })
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(Running { ask, mut wake, thread }) = self.running.take() {
            drop(ask);
            wake.write_all(&[0]).ok();
            thread.join().ok();
        }
    }
}

impl From<mpsc::Receiver<io::Result<Vec<u8>>>> for Chunks {
    fn from(receive: mpsc::Receiver<io::Result<Vec<u8>>>) -> Chunks {
        Chunks::from_source(Box::new(receive))
    }
}

impl Chunks {
    pub fn from_source(source: Box<dyn Source>) -> Chunks {
        Chunks { source: Some(source) }
    }

    // As cancel safe as the source.
    async fn recv(&mut self) -> Option<io::Result<Vec<u8>>> {
        self.source.as_mut()?.next().await
    }

    // Drops the source: after this nothing reads the input.
    fn stop(&mut self) {
        self.source = None;
    }
}

/// The state after a key: "up", "down", "space", "a", "enter", "cancel"; any other changes nothing.
pub fn reduce_key(state: &State, key: &str) -> State {
    let mut next = state.clone();
    let count = state.count;
    match key {
        "up" if count == 0 => next.cursor = 0,
        "up" => next.cursor = state.cursor.saturating_add(count - 1) % count,
        "down" if count == 0 => next.cursor = 0,
        "down" => next.cursor = state.cursor.saturating_add(1) % count,
        "space" => {
            match next.selected.iter().position(|at| *at == state.cursor) {
                Some(at) => drop(next.selected.remove(at)),
                None => next.selected.push(state.cursor),
            }
            next.selected.sort_unstable();
        }
        "a" if next.selected.len() == count => next.selected.clear(),
        "a" => next.selected = (0..count).collect(),
        "enter" => next.done = true,
        "cancel" => next.cancelled = true,
        _ => {}
    }
    next
}

/// The numbers of a line without a terminal, from 0 and sorted.
pub fn parse_number_selection(text: &str, count: usize) -> Result<Vec<usize>, String> {
    let trimmed = js::trim(text);
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if js::lower(trimmed) == "all" {
        return Ok((0..count).collect());
    }
    let mut picked = BTreeSet::new();
    let tokens = trimmed
        .split(|c: char| c == ',' || js::is_space(c))
        .filter(|t| !t.is_empty());
    for token in tokens {
        // A number too big for this machine is above every count.
        let number = token
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| token.parse::<usize>().unwrap_or(usize::MAX));
        match number.filter(|n| (1..=count).contains(n)) {
            Some(n) => picked.insert(n - 1),
            None => {
                return Err(format!(
                    "invalid choice \"{token}\": enter numbers from 1 to {count}, or \"all\""
                ));
            }
        };
    }
    Ok(picked.into_iter().collect())
}

// The keys of a piece of input of a terminal.
fn parse_keys(text: &str) -> Vec<&'static str> {
    let mut keys = Vec::new();
    let mut signs = text.chars().peekable();
    while let Some(c) = signs.next() {
        let key = match c {
            '\u{1b}' => {
                if signs.next_if(|c| matches!(c, '[' | 'O')).is_none() {
                    "cancel"
                } else {
                    while signs.next_if(|c| ('\u{30}'..='\u{3f}').contains(c)).is_some() {}
                    match signs.next() {
                        Some('A') => "up",
                        Some('B') => "down",
                        _ => continue,
                    }
                }
            }
            '\u{3}' | 'q' | 'Q' => "cancel",
            'k' => "up",
            'j' => "down",
            ' ' => "space",
            'a' | 'A' => "a",
            '\r' | '\n' => "enter",
            _ => continue,
        };
        keys.push(key);
    }
    keys
}

fn describe(item: &Item) -> String {
    match item.hint.as_deref().filter(|hint| !hint.is_empty()) {
        Some(hint) => format!("{}  {hint}", item.label),
        None => item.label.clone(),
    }
}

// The error of a write or a read, in the words of Node where the system gave it.
fn said(error: &io::Error, syscall: &str) -> String {
    js::system_error(error, syscall, &[])
}

fn put(output: &mut (dyn Write + Send), text: &str) -> Result<(), String> {
    let written = output.write_all(text.as_bytes()).and_then(|()| output.flush());
    written.map_err(|error| said(&error, "write"))
}

// The screen of the picker: the title, one row for each item, and the keys; `drawn` rows are written over.
fn draw(title: &str, items: &[Item], state: &State, width: Option<usize>, drawn: usize) -> (String, usize) {
    let rows = items.iter().enumerate().map(|(i, item)| {
        let mark = if state.selected.contains(&i) { 'x' } else { ' ' };
        let pointer = if i == state.cursor { '>' } else { ' ' };
        format!("{pointer} [{mark}] {}", describe(item))
    });
    let keys = "(up/down or j/k move, space toggles, a toggles all, enter confirms, q cancels)";
    let rows = std::iter::once(title.to_owned()).chain(rows).chain([keys.to_owned()]);
    let cut = |row: String| match width {
        Some(width) => js::slice(&row, 0, Some(i64::try_from(width.max(1)).unwrap_or(i64::MAX))),
        None => row,
    };
    let rows: Vec<String> = rows.map(cut).collect();
    let rewind = if drawn > 0 {
        format!("\u{1b}[{drawn}A\r\u{1b}[J")
    } else {
        String::new()
    };
    (format!("{rewind}{}\n", rows.join("\n")), rows.len())
}

// Resolves once the flag is true; never when nothing can set it any more.
async fn stopped(stop: &mut Stop) {
    if stop.wait_for(|stopped| *stopped).await.is_err() {
        std::future::pending::<()>().await;
    }
}

async fn pick(
    title: &str,
    items: &[Item],
    input: &mut Chunks,
    output: &mut (dyn Write + Send),
    screen: &dyn Screen,
    mut stop: Stop,
) -> Result<State, String> {
    let mut state = State {
        count: items.len(),
        ..State::default()
    };
    let width = || screen.columns().map(|columns| columns.saturating_sub(1));
    put(output, HIDE_CURSOR)?;
    let (text, mut drawn) = draw(title, items, &state, width(), 0);
    put(output, &text)?;
    while !state.done && !state.cancelled {
        let chunk = tokio::select! {
            biased;
            () = stopped(&mut stop) => None,
            chunk = input.recv() => chunk,
        };
        let Some(chunk) = chunk else {
            state.cancelled = true;
            break;
        };
        let chunk = chunk.map_err(|error| said(&error, "read"))?;
        for key in parse_keys(&String::from_utf8_lossy(&chunk)) {
            state = reduce_key(&state, key);
            if state.done || state.cancelled {
                break;
            }
        }
        let (text, rows) = draw(title, items, &state, width(), drawn);
        put(output, &text)?;
        drawn = rows;
    }
    Ok(state)
}

/// The picker on a terminal; None when it was cancelled. `stop` cancels as SIGTERM and SIGHUP do.
pub async fn raw_checkbox(
    title: &str,
    items: &[Item],
    input: &mut Chunks,
    output: &mut (dyn Write + Send),
    screen: &dyn Screen,
    stop: Stop,
) -> Result<Option<Vec<usize>>, String> {
    let raw = screen.raw().map_err(|error| said(&error, "setRawMode"));
    let got = match raw {
        Ok(raw) => {
            let got = pick(title, items, input, output, screen, stop).await;
            // Before the mode is taken back: the reader must not be in a read that then waits for a whole line.
            input.stop();
            drop(raw);
            got
        }
        Err(error) => Err(error),
    };
    // The terminal may already be gone.
    put(output, SHOW_CURSOR).ok();
    got.map(|state| (!state.cancelled).then_some(state.selected))
}

// The lines of the input, as readline cuts them: at CR LF, LF, CR, U+2028 and U+2029, and what is left at the end.
struct Lines<'a> {
    input: &'a mut Chunks,
    buffer: Vec<u8>,
    // The last line ended with a CR: an LF right after it is part of that end.
    after_cr: bool,
}

impl Lines<'_> {
    fn cut(&mut self) -> Option<String> {
        if self.after_cr && !self.buffer.is_empty() {
            self.after_cr = false;
            if self.buffer.first() == Some(&b'\n') {
                self.buffer.remove(0);
            }
        }
        let ends = |at: usize| match self.buffer.get(at..)? {
            [b'\n' | b'\r', ..] => Some(1),
            [0xe2, 0x80, 0xa8 | 0xa9, ..] => Some(3),
            _ => None,
        };
        let (at, length) = (0..self.buffer.len()).find_map(|at| Some((at, ends(at)?)))?;
        self.after_cr = self.buffer.get(at) == Some(&b'\r');
        let line = String::from_utf8_lossy(self.buffer.get(..at)?).into_owned();
        self.buffer.drain(..at + length);
        Some(line)
    }

    async fn next(&mut self) -> Result<Option<String>, String> {
        loop {
            if let Some(line) = self.cut() {
                return Ok(Some(line));
            }
            match self.input.recv().await {
                Some(Ok(chunk)) => self.buffer.extend_from_slice(&chunk),
                Some(Err(error)) => return Err(said(&error, "read")),
                None if self.buffer.is_empty() => return Ok(None),
                None => {
                    let line = String::from_utf8_lossy(&self.buffer).into_owned();
                    self.buffer.clear();
                    return Ok(Some(line));
                }
            }
        }
    }
}

/// The picker without a terminal; None at the end of the input. A wrong line is asked for once more.
pub async fn line_checkbox(
    title: &str,
    items: &[Item],
    input: &mut Chunks,
    output: &mut (dyn Write + Send),
) -> Result<Option<Vec<usize>>, String> {
    let mut lines = Lines {
        input,
        buffer: Vec::new(),
        after_cr: false,
    };
    put(output, &format!("{title}\n"))?;
    for (i, item) in items.iter().enumerate() {
        put(output, &format!("  {}) {}\n", i + 1, describe(item)))?;
    }
    let mut wrong = String::new();
    for _ in 0..2 {
        put(output, "Choose (numbers like 1,3 or \"all\", empty for none): ")?;
        let Some(line) = lines.next().await? else {
            return Ok(None);
        };
        match parse_number_selection(&line, items.len()) {
            Ok(picked) => return Ok(Some(picked)),
            Err(message) => {
                put(output, &format!("{message}\n"))?;
                wrong = message;
            }
        }
    }
    Err(wrong)
}

// The terminal of this process: keys from standard input, the screen on standard error.
struct Own;

impl Screen for Own {
    fn columns(&self) -> Option<usize> {
        // SAFETY: winsize is a plain C struct; all zeros is a value of it.
        let mut size: libc::winsize = unsafe { std::mem::zeroed() };
        // SAFETY: the ioctl writes into the struct that the pointer names, and fails for what is no terminal.
        let failed = unsafe { libc::ioctl(libc::STDERR_FILENO, libc::TIOCGWINSZ, &raw mut size) } != 0;
        (!failed).then(|| usize::from(size.ws_col))
    }

    fn raw(&self) -> io::Result<Box<dyn Any + Send>> {
        Ok(Box::new(RawMode::enter(libc::STDIN_FILENO)?))
    }
}

// Waits until the input can be read; false when the picker ended it.
fn wait_for_input(input: RawFd, wake: &io::PipeReader) -> bool {
    let poll_of = |fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let mut waits = [poll_of(input), poll_of(wake.as_raw_fd())];
    loop {
        // SAFETY: poll reads and writes the two structs that the pointer and the length name.
        let ready = unsafe { libc::poll(waits.as_mut_ptr(), 2, -1) };
        if ready >= 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return waits[1].revents == 0;
        }
    }
}

// Standard input, read by a thread of its own that `Chunks::stop` ends.
fn standard_input() -> io::Result<Chunks> {
    let (send, receive) = mpsc::channel(1);
    let (ask, asked) = std::sync::mpsc::channel::<()>();
    let (woken, wake) = io::pipe()?;
    let thread = std::thread::spawn(move || {
        let mut piece = [0_u8; 65536];
        while asked.recv().is_ok() && wait_for_input(libc::STDIN_FILENO, &woken) {
            // SAFETY: read writes at most the length of the buffer into it.
            let read = unsafe { libc::read(libc::STDIN_FILENO, piece.as_mut_ptr().cast(), piece.len()) };
            let chunk = match usize::try_from(read) {
                Ok(0) => return,
                Ok(length) => Ok(piece.get(..length).unwrap_or_default().to_vec()),
                Err(_) => Err(io::Error::last_os_error()),
            };
            let failed = chunk.is_err();
            if send.blocking_send(chunk).is_err() || failed {
                return;
            }
        }
    });
    Ok(Chunks::from_source(Box::new(Reader {
        running: Some(Running { ask, wake, thread }),
        receive,
        asked: false,
    })))
}

/// The picker of this process (`checkbox`): with keys when standard input is a terminal, else with numbers. The screen
/// is on standard error. The numbers of the picked items, or None when it was cancelled.
pub async fn checkbox(title: &str, items: &[Item]) -> Result<Option<Vec<usize>>, String> {
    let mut input = standard_input().map_err(|error| said(&error, "pipe"))?;
    let mut output = io::stderr();
    // SAFETY: isatty only asks about a descriptor.
    if unsafe { libc::isatty(libc::STDIN_FILENO) } != 1 {
        return line_checkbox(title, items, &mut input, &mut output).await;
    }
    let (send, stop) = watch::channel(false);
    let _claim = Claim::new();
    let listen = |kind| signal(kind).map_err(|error| said(&error, "sigaction"));
    let (mut term, mut hup) = (listen(SignalKind::terminate())?, listen(SignalKind::hangup())?);
    let watched = async {
        tokio::select! {
            _ = term.recv() => {}
            _ = hup.recv() => {}
        }
        send.send(true).ok();
        std::future::pending::<()>().await;
    };
    tokio::select! {
        biased;
        got = raw_checkbox(title, items, &mut input, &mut output, &Own, stop) => got,
        () = watched => Ok(None),
    }
}

#[cfg(test)]
mod tests;
