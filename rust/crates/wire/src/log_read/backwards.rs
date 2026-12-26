//! The lines of a log file from its last one to its first, read from the end as far as they are asked for: the last
//! rows of a long log need only its end.

use ksp_base::{Object, js};
use serde_json::Value;
use std::fs::File;
use std::os::unix::fs::FileExt;

// What is read at once, at least.
const STEP: usize = 128 * 1024;

/// The entries of a log that are JSON objects, the last one first: those of `audit::read_audit_entries`, turned round.
/// That one decodes and parses the whole file. The entries are the same: a line break is one byte in UTF-8 that is part
/// of no other sign, also in a broken text, so each line is decoded for itself as it is in the whole; and what a line
/// says depends on no other line.
pub fn entries(file: &str) -> impl Iterator<Item = Object> + use<> {
    let mut lines = Lines::open(file);
    std::iter::from_fn(move || {
        loop {
            if let Some(entry) = lines.as_mut()?.next_line(entry_of)? {
                return Some(entry);
            }
        }
    })
}

fn entry_of(line: &[u8]) -> Option<Object> {
    let line = String::from_utf8_lossy(line);
    // Only half a surrogate pair, `\ud800` to `\udfff`, needs the copy that `parse_lossy` makes.
    let parsed = if line.contains("\\ud") || line.contains("\\uD") {
        js::parse_lossy(&line)
    } else {
        js::parse(&line)
    };
    match parsed {
        Ok(Value::Object(entry)) => Some(entry),
        _ => None,
    }
}

struct Lines {
    file: File,
    // Where the part that is held begins in the file.
    at: u64,
    held: Vec<u8>,
    done: bool,
}

impl Lines {
    // None for a file that cannot be read. What is no plain file has no size to read back from, and is read whole.
    fn open(path: &str) -> Option<Self> {
        let file = File::open(path).ok()?;
        let found = file.metadata().ok()?;
        let (at, held) = if found.is_file() && found.len() > 0 {
            (found.len(), Vec::new())
        } else {
            (0, std::fs::read(path).ok()?)
        };
        let done = false;
        Some(Lines { file, at, held, done })
    }

    // What `read` says of the line before the one it was given last; None when there is none, or it cannot be read.
    fn next_line<T>(&mut self, read: impl Fn(&[u8]) -> T) -> Option<T> {
        let mut unseen = self.held.len();
        while !self.done {
            let part = self.held.get(..unseen)?;
            if let Some(end) = part.iter().rposition(|byte| *byte == b'\n') {
                let said = read(self.held.get(end + 1..)?);
                self.held.truncate(end);
                return Some(said);
            }
            if self.at == 0 {
                self.done = true;
                return Some(read(&self.held));
            }
            unseen = self.read_before()?;
        }
        None
    }

    // Puts the part of the file before the one that is held in front of it, and gives its length. It is at least as
    // long as what is held, so that a very long line is moved only a few times.
    fn read_before(&mut self) -> Option<usize> {
        let step = usize::try_from(self.at)
            .unwrap_or(usize::MAX)
            .min(STEP.max(self.held.len()));
        let mut part = vec![0; step];
        self.at -= step as u64;
        self.file.read_exact_at(&mut part, self.at).ok()?;
        part.append(&mut self.held);
        self.held = part;
        Some(step)
    }
}
