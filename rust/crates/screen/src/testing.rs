//! Stand-ins of a terminal for the tests, as test/start-screen-grid.js: a small model that plays the codes written to it
//! onto a grid of cells, and a console that tells whether raw mode is on.

use std::any::Any;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use ksp_base::traits::Boxed;
use ksp_secrets::cleared::Cleared;
use ksp_secrets::terminal::{Console, Keys};
use ksp_start::io::Stream;
use tokio::sync::mpsc;

const VARIATION: char = '\u{fe0f}';

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// The cells that one sign takes on this model, by a table of its own, not the one of the log.
fn cells_of(sign: char) -> usize {
    let code = u32::from(sign);
    if (0x300..=0x36f).contains(&code) {
        return 0;
    }
    let wide = [
        (0x1100, 0x115f),
        (0x2e80, 0xa4cf),
        (0xac00, 0xd7a3),
        (0xf900, 0xfaff),
        (0xfe30, 0xfe4f),
        (0xff00, 0xff60),
        (0xffe0, 0xffe6),
        (0x1f300, 0x1f64f),
        (0x1f900, 0x1f9ff),
        (0x20000, 0x3fffd),
    ];
    if wide.iter().any(|&(low, high)| (low..=high).contains(&code)) {
        2
    } else {
        1
    }
}

type Screen = Vec<Vec<String>>;

fn blank_row(columns: usize) -> Vec<String> {
    vec![" ".to_owned(); columns]
}

fn blank(columns: usize, rows: usize) -> Screen {
    (0..rows).map(|_| blank_row(columns)).collect()
}

fn text_of(row: &[String]) -> String {
    ksp_base::js::trim_end(&row.concat()).to_owned()
}

#[derive(Default)]
pub struct Model {
    pub columns: usize,
    pub rows: usize,
    /// None where the output has no size.
    pub told: Option<(Option<u64>, Option<u64>)>,
    pub alternate: bool,
    pub cursor_shown: bool,
    pub wrap: bool,
    pub paste: bool,
    pub switches: Vec<&'static str>,
    pub overflows: Vec<(bool, char)>,
    pub unknown: Vec<String>,
    pub text: String,
    normal: Screen,
    full: Screen,
    cursor: (usize, usize),
    saved: (usize, usize),
    last: Option<(usize, usize)>,
    last_width: usize,
    mark: usize,
    failures: usize,
    failure: String,
}

impl Model {
    fn cells(&mut self) -> &mut Screen {
        if self.alternate {
            &mut self.full
        } else {
            &mut self.normal
        }
    }

    fn line_feed(&mut self) {
        self.cursor.1 = 0;
        if self.cursor.0 + 1 < self.rows {
            self.cursor.0 += 1;
            return;
        }
        let columns = self.columns;
        self.cells().remove(0);
        self.cells().push(blank_row(columns));
    }

    fn join(&mut self, sign: char) {
        if let Some((row, col)) = self.last {
            self.cells()[row][col].push(sign);
        }
    }

    fn put(&mut self, sign: char, width: usize) {
        if width == 0 {
            return self.join(sign);
        }
        if self.cursor.1 + width > self.columns {
            self.overflows.push((self.alternate, sign));
            if self.wrap {
                self.line_feed();
            } else {
                self.cursor.1 = self.columns.saturating_sub(width);
            }
        }
        let (row, col) = self.cursor;
        let cells = self.cells();
        cells[row][col] = sign.to_string();
        if width == 2 && col + 1 < cells[row].len() {
            cells[row][col + 1] = String::new();
        }
        self.last = Some((row, col));
        self.cursor.1 += width;
        self.last_width = width;
    }

    fn mode(&mut self, number: &str, on: bool) -> bool {
        match number {
            "1049" => {
                if on {
                    self.saved = self.cursor;
                    self.full = blank(self.columns, self.rows);
                } else {
                    self.cursor = self.saved;
                }
                self.alternate = on;
                self.switches.push(if on { "alternate" } else { "normal" });
            }
            "25" => self.cursor_shown = on,
            "7" => self.wrap = on,
            "2004" => self.paste = on,
            _ => return false,
        }
        true
    }

    fn csi(&mut self, params: &str, last: char) {
        let digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
        let known = match last {
            'h' | 'l' if params.starts_with('?') => self.mode(&params[1..], last == 'h'),
            'm' => params.bytes().all(|b| b.is_ascii_digit() || b == b';'),
            'H' => {
                let pair = if params.is_empty() {
                    Some(("1", "1"))
                } else {
                    params.split_once(';').filter(|(row, col)| digits(row) && digits(col))
                };
                pair.map(|(row, col)| {
                    let place = |text: &str, size: usize| text.parse::<usize>().unwrap_or(1).clamp(1, size) - 1;
                    self.cursor = (place(row, self.rows), place(col, self.columns));
                })
                .is_some()
            }
            'K' if params.is_empty() || params == "0" => {
                let (row, col, columns) = (self.cursor.0, self.cursor.1, self.columns);
                for col in col..columns {
                    self.cells()[row][col] = " ".to_owned();
                }
                true
            }
            _ => false,
        };
        if !known {
            self.unknown.push(format!("ESC[{params}{last}"));
        }
    }

    fn play(&mut self, text: &str) {
        let mut signs = text.chars().peekable();
        while let Some(sign) = signs.next() {
            match sign {
                '\u{1b}' => {
                    if signs.next_if_eq(&'[').is_none() {
                        let after = signs.next().map(String::from).unwrap_or_default();
                        self.unknown.push(format!("ESC{after}"));
                        continue;
                    }
                    let mut params = String::new();
                    while let Some(sign) = signs.next_if(|sign| (' '..='?').contains(sign)) {
                        params.push(sign);
                    }
                    let last = signs.next().unwrap_or(' ');
                    self.csi(&params, last);
                }
                '\r' => self.cursor.1 = 0,
                '\n' => self.line_feed(),
                '\0'..='\u{1f}' | '\u{7f}'..='\u{9f}' => self.unknown.push(format!("U+{:x}", u32::from(sign))),
                VARIATION => self.join(sign),
                sign => self.put(sign, cells_of(sign)),
            }
        }
    }
}

/// The output. A clone is the same terminal.
#[derive(Clone)]
pub struct Grid(Arc<Mutex<Model>>, Arc<Stall>);

// While set, a write waits, as to a terminal that nobody reads.
#[derive(Default)]
struct Stall {
    set: Mutex<bool>,
    ended: Condvar,
}

impl Grid {
    pub fn new(columns: usize, rows: usize) -> Grid {
        let model = Model {
            columns,
            rows,
            cursor_shown: true,
            wrap: true,
            normal: blank(columns, rows),
            full: blank(columns, rows),
            ..Model::default()
        };
        Grid(Arc::new(Mutex::new(model)), Arc::default())
    }

    pub fn stall(&self, on: bool) {
        *lock(&self.1.set) = on;
        self.1.ended.notify_all();
    }

    pub fn model(&self) -> MutexGuard<'_, Model> {
        lock(&self.0)
    }

    /// The next `count` writes fail, as those to a terminal that is gone.
    pub fn fail_next(&self, why: &str, count: usize) {
        let mut model = self.model();
        model.failures = count;
        model.failure = why.to_owned();
    }

    /// The rows of the screen that shows now, each without the spaces at its end.
    pub fn screen_rows(&self) -> Vec<String> {
        let mut model = self.model();
        model.cells().iter().map(|row| text_of(row)).collect()
    }

    /// The text written since the last call.
    pub fn since(&self) -> String {
        let mut model = self.model();
        let text = model.text[model.mark..].to_owned();
        model.mark = model.text.len();
        text
    }

    pub fn resize(&self, columns: usize, rows: usize) {
        let mut model = self.model();
        for screen in [true, false] {
            let old = std::mem::take(if screen { &mut model.full } else { &mut model.normal });
            let new = (0..rows)
                .map(|row| {
                    let mut kept = old.get(row).cloned().unwrap_or_default();
                    kept.resize(columns, " ".to_owned());
                    kept
                })
                .collect();
            *(if screen { &mut model.full } else { &mut model.normal }) = new;
        }
        model.columns = columns;
        model.rows = rows;
        model.cursor = (model.cursor.0.min(rows - 1), model.cursor.1.min(columns));
    }
}

impl Stream for Grid {
    fn write(&self, text: &str) -> io::Result<()> {
        let mut stalled = lock(&self.1.set);
        while *stalled {
            stalled = self.1.ended.wait(stalled).unwrap_or_else(PoisonError::into_inner);
        }
        drop(stalled);
        let mut model = self.model();
        if model.failures > 0 {
            model.failures -= 1;
            return Err(io::Error::other(model.failure.clone()));
        }
        model.text.push_str(text);
        model.play(text);
        Ok(())
    }

    fn is_tty(&self) -> bool {
        true
    }

    fn columns(&self) -> Option<u64> {
        let model = self.model();
        model.told.map_or(Some(model.columns as u64), |told| told.0)
    }

    fn rows(&self) -> Option<u64> {
        let model = self.model();
        model.told.map_or(Some(model.rows as u64), |told| told.1)
    }

    fn device(&self) -> Option<u64> {
        Some(1)
    }
}

#[derive(Default)]
pub struct Raw {
    pub on: bool,
    pub calls: Vec<bool>,
    /// Setting raw mode on fails with this.
    pub fail: Option<String>,
    /// The readers of the input that live now.
    pub reading: usize,
}

/// The input: raw mode and the reading of it.
#[derive(Default)]
pub struct Pad {
    pub raw: Arc<Mutex<Raw>>,
    chunks: Mutex<Option<mpsc::UnboundedSender<io::Result<Vec<u8>>>>>,
}

impl Pad {
    pub fn new() -> Arc<Pad> {
        Arc::new(Pad::default())
    }

    pub fn raw(&self) -> MutexGuard<'_, Raw> {
        lock(&self.raw)
    }

    /// Bytes that the terminal sends; an empty piece is the end of the input.
    pub fn send(&self, bytes: &[u8]) {
        if let Some(chunks) = &*lock(&self.chunks) {
            chunks.send(Ok(bytes.to_vec())).ok();
        }
    }

    pub fn fail(&self, why: &str) {
        if let Some(chunks) = &*lock(&self.chunks) {
            chunks.send(Err(io::Error::other(why.to_owned()))).ok();
        }
    }
}

struct RawOn(Arc<Mutex<Raw>>);

impl Drop for RawOn {
    fn drop(&mut self) {
        let mut raw = lock(&self.0);
        raw.on = false;
        raw.calls.push(false);
    }
}

struct Typing {
    raw: Arc<Mutex<Raw>>,
    chunks: mpsc::UnboundedReceiver<io::Result<Vec<u8>>>,
}

impl Keys for Typing {
    fn next(&mut self) -> Boxed<'_, io::Result<Cleared>> {
        Box::pin(async move {
            match self.chunks.recv().await {
                Some(chunk) => chunk.map(Cleared::new),
                None => std::future::pending().await,
            }
        })
    }

    fn end(&mut self) -> Vec<Cleared> {
        Vec::new()
    }
}

impl Drop for Typing {
    fn drop(&mut self) {
        lock(&self.raw).reading -= 1;
    }
}

impl Console for Pad {
    fn is_terminal(&self) -> bool {
        true
    }

    fn raw(&self) -> io::Result<Box<dyn Any + Send>> {
        let mut raw = lock(&self.raw);
        if let Some(why) = &raw.fail {
            return Err(io::Error::other(why.clone()));
        }
        raw.on = true;
        raw.calls.push(true);
        Ok(Box::new(RawOn(self.raw.clone())))
    }

    fn keys(&self) -> io::Result<Box<dyn Keys>> {
        let (send, chunks) = mpsc::unbounded_channel();
        *lock(&self.chunks) = Some(send);
        lock(&self.raw).reading += 1;
        Ok(Box::new(Typing {
            raw: self.raw.clone(),
            chunks,
        }))
    }

    fn write(&self, _text: &str) {}

    fn interrupt(&self) {}

    fn hung_up(&self) -> Boxed<'_, ()> {
        Box::pin(std::future::pending())
    }
}
