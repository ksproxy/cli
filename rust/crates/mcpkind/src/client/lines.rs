//! The lines of a byte stream and the messages of a server, as both transports read them.

use ksp_base::js;
use serde_json::Value;

/// Splits what is read into lines. A line never grows past `limit` bytes: at the limit `skip` is told and the rest of
/// the line is left out up to its newline without being kept.
pub(crate) struct Lines {
    limit: usize,
    line: Vec<u8>,
    skipping: bool,
}

impl Lines {
    pub fn new(limit: usize) -> Lines {
        Lines {
            limit,
            line: Vec::new(),
            skipping: false,
        }
    }

    pub fn push(&mut self, mut chunk: &[u8], mut on_line: impl FnMut(&[u8]), mut skip: impl FnMut()) {
        loop {
            let at = chunk.iter().position(|&b| b == b'\n');
            let piece = at.map_or(chunk, |at| chunk.get(..at).unwrap_or_default());
            if !self.skipping {
                if self.line.len() + piece.len() > self.limit {
                    self.skipping = true;
                    self.line = Vec::new();
                    skip();
                } else {
                    self.line.extend_from_slice(piece);
                }
            }
            let Some(at) = at else { return };
            if !self.skipping {
                on_line(&self.line);
            }
            self.line = Vec::new();
            self.skipping = false;
            chunk = chunk.get(at + 1..).unwrap_or_default();
        }
    }
}

/// A message of a server. Many are JavaScript and cut a text in the middle of a character; JSON.stringify then writes
/// half a surrogate pair as an escape, which is read as U+FFFD, as ksproxy would write it.
pub(crate) fn message_of(text: &str) -> Result<Value, js::NotJson> {
    js::parse(text).or_else(|_| js::parse_lossy(text))
}
