//! The connection under hyper, watched for what hyper does not tell: the lines of a reply's head in the order they came,
//! how many early replies go before it, and, on the way out, the one header that Node spells with capitals.

use crate::traits::Duplex;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, ready};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// The header lines of a reply that Node reads; what is behind them it drops.
const LINES_KEPT: usize = 1000;
/// The most early replies (1xx) before the reply. Node takes any number until the time is over.
const MOST_EARLY: usize = 100;
/// The most bytes up to the end of the head, the early replies included.
const MOST_SEEN: usize = 64 * 1024;
const PLAIN: &[u8] = b"\r\ncontent-length: 0\r\n";
const CAPITALS: &[u8] = b"\r\nContent-Length: 0\r\n";

/// What was seen of the reply so far.
#[derive(Default)]
struct Seen {
    bytes: Vec<u8>,
    /// Where the next line starts, and where the lines behind the status line of this reply start.
    line: usize,
    lines: Option<usize>,
    early: usize,
    /// Where the head of the reply ends, its empty line not counted.
    end: Option<usize>,
}

impl Seen {
    fn take(&mut self, data: &[u8]) -> io::Result<()> {
        if self.end.is_some() {
            return Ok(());
        }
        self.bytes.extend_from_slice(data);
        while self.end.is_none() {
            let rest = self.bytes.get(self.line..).unwrap_or_default();
            let Some(length) = rest.iter().position(|&b| b == b'\n') else {
                break;
            };
            let line = rest.get(..length).unwrap_or_default();
            let empty = line.is_empty() || line == b"\r";
            let (start, next) = (self.line, self.line + length + 1);
            self.line = next;
            match self.lines {
                // An empty line before a status line is left.
                None if empty => {}
                None => self.lines = Some(next),
                Some(from) if empty => {
                    // "HTTP/1.1 103 ...": another reply follows one of the 1xx, but not a switch of protocol.
                    let status = self.status_before(from);
                    if status.first() == Some(&b'1') && status != b"101" {
                        self.early += 1;
                        self.lines = None;
                    } else {
                        self.end = Some(start);
                    }
                }
                Some(_) => {}
            }
        }
        if self.early > MOST_EARLY || (self.end.is_none() && self.bytes.len() > MOST_SEEN) {
            return Err(io::Error::other("too much before the reply"));
        }
        Ok(())
    }

    /// The status of the status line that ends before `from`.
    fn status_before(&self, from: usize) -> &[u8] {
        let head = self.bytes.get(..from.saturating_sub(1)).unwrap_or_default();
        let line = head.rsplit(|&b| b == b'\n').next().unwrap_or_default();
        line.split(|&b| b == b' ').nth(1).unwrap_or_default()
    }

    /// Every header of the reply in the order it came: the name in lower case, the value with each byte as one
    /// character.
    fn headers(&self) -> Vec<(String, String)> {
        let lines = self.lines.zip(self.end).and_then(|(from, to)| self.bytes.get(from..to));
        let lines = lines.unwrap_or_default().split(|&b| b == b'\n');
        let text = |bytes: &[u8]| bytes.iter().map(|&b| char::from(b)).collect::<String>();
        lines
            .filter_map(|line| {
                let colon = line.iter().position(|&b| b == b':')?;
                let (name, value) = line.split_at(colon);
                let value = value.get(1..)?;
                let value = text(value.strip_suffix(b"\r").unwrap_or(value));
                Some((
                    text(name).to_ascii_lowercase(),
                    value.trim_matches([' ', '\t']).to_owned(),
                ))
            })
            .collect()
    }

    /// Every value of one header among the lines that `http` of Node reads, joined by ", ".
    fn header(&self, name: &str) -> Option<String> {
        let kept: Vec<_> = self.headers().into_iter().take(LINES_KEPT).collect();
        super::fetch::header_of(&kept, name)
    }
}

/// What the head of a reply held, for after hyper has read it. It holds what a server sent: no `Debug`.
#[derive(Clone, Default)]
pub(super) struct Head(Arc<Mutex<Seen>>);

impl Head {
    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn header(&self, name: &str) -> Option<String> {
        self.seen().header(name)
    }

    pub(super) fn headers(&self) -> Vec<(String, String)> {
        self.seen().headers()
    }
}

pub(super) struct Watched {
    stream: Box<dyn Duplex>,
    head: Head,
    /// The request says "content-length: 0" for a method that Node adds it to itself, in capitals.
    capitals: bool,
    /// The bytes written, and where those two letters are.
    written: usize,
    found: Option<usize>,
}

impl Watched {
    pub(super) fn new(stream: Box<dyn Duplex>, head: Head, capitals: bool) -> Self {
        Watched {
            stream,
            head,
            capitals,
            written: 0,
            found: None,
        }
    }
}

impl AsyncRead for Watched {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buffer.filled().len();
        ready!(Pin::new(&mut self.stream).poll_read(context, buffer))?;
        let new = buffer.filled().get(before..).unwrap_or_default();
        Poll::Ready(self.head.seen().take(new))
    }
}

impl AsyncWrite for Watched {
    fn poll_write(mut self: Pin<&mut Self>, context: &mut Context<'_>, data: &[u8]) -> Poll<io::Result<usize>> {
        if !self.capitals {
            return Pin::new(&mut self.stream).poll_write(context, data);
        }
        // The first write holds the whole head: its place is kept, for a write that takes only a part.
        if self.written == 0 && self.found.is_none() {
            self.found = data.windows(PLAIN.len()).position(|w| w == PLAIN);
        }
        let mut spelled = data.to_vec();
        if let Some(found) = self.found {
            let differ = PLAIN.iter().zip(CAPITALS).enumerate().filter(|(_, (a, b))| a != b);
            for (at, (_, &capital)) in differ {
                if let Some(byte) = (found + at).checked_sub(self.written).and_then(|i| spelled.get_mut(i)) {
                    *byte = capital;
                }
            }
        }
        let wrote = ready!(Pin::new(&mut self.stream).poll_write(context, &spelled))?;
        self.written += wrote;
        Poll::Ready(Ok(wrote))
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}
