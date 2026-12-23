//! What the two MCP servers on stdin and stdout share: the lines of the input, the output that never holds up the
//! reading, and what stops a server.

use ksp_base::started;
use std::io;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::{mpsc, watch};

// How many bytes at the end are a character that is not finished, as the decoder of Node judges it: a first byte that
// asks for more bytes than follow it. Node never writes those.
fn unfinished(bytes: &[u8]) -> usize {
    let following = bytes.iter().rev().take(3).take_while(|b| *b & 0xc0 == 0x80).count();
    let first = bytes.len().checked_sub(following + 1).and_then(|at| bytes.get(at));
    let asks = match first {
        Some(b) if b & 0xe0 == 0xc0 => 2,
        Some(b) if b & 0xf0 == 0xe0 => 3,
        Some(b) if b & 0xf8 == 0xf0 => 4,
        _ => 0,
    };
    if asks > following + 1 { following + 1 } else { 0 }
}

/// The lines of the input as `readline` of Node cuts them: at `\r\n`, `\n`, `\r`, U+2028 and U+2029. A byte that is
/// not UTF-8 becomes U+FFFD, and no line is too long.
pub struct Lines<R> {
    input: R,
    buffer: Vec<u8>,
    // How far the buffer was looked through without an end of line.
    seen: usize,
    // The last line ended with `\r`: a `\n` that comes next belongs to it.
    after_return: bool,
    ended: bool,
}

impl<R: AsyncRead + Unpin> Lines<R> {
    pub fn new(input: R) -> Self {
        Lines {
            input,
            buffer: Vec::new(),
            seen: 0,
            after_return: false,
            ended: false,
        }
    }

    // The next line that the buffer holds whole.
    fn take(&mut self) -> Option<String> {
        if self.after_return && !self.buffer.is_empty() {
            self.after_return = false;
            if self.buffer.first() == Some(&b'\n') {
                self.buffer.remove(0);
            }
        }
        while let Some(&byte) = self.buffer.get(self.seen) {
            let length = match byte {
                b'\n' | b'\r' => 1,
                0xe2 => match (self.buffer.get(self.seen + 1), self.buffer.get(self.seen + 2)) {
                    (Some(0x80), Some(0xa8 | 0xa9)) => 3,
                    // The rest of a separator may still come.
                    (None, _) | (Some(0x80), None) if !self.ended => return None,
                    _ => 0,
                },
                _ => 0,
            };
            if length == 0 {
                self.seen += 1;
                continue;
            }
            self.after_return = byte == b'\r';
            let rest = self.buffer.split_off(self.seen + length);
            let mut line = std::mem::replace(&mut self.buffer, rest);
            line.truncate(self.seen);
            self.seen = 0;
            return Some(String::from_utf8_lossy(&line).into_owned());
        }
        if self.ended {
            self.buffer.truncate(self.buffer.len() - unfinished(&self.buffer));
            self.seen = 0;
            if !self.buffer.is_empty() {
                return Some(String::from_utf8_lossy(&std::mem::take(&mut self.buffer)).into_owned());
            }
        }
        None
    }

    /// The next line, or None at the end of the input. It can be dropped while it waits: nothing is lost.
    pub async fn next(&mut self) -> io::Result<Option<String>> {
        loop {
            if let Some(line) = self.take() {
                return Ok(Some(line));
            }
            if self.ended {
                return Ok(None);
            }
            self.buffer.reserve(8 * 1024);
            if self.input.read_buf(&mut self.buffer).await? == 0 {
                self.ended = true;
            }
        }
    }
}

/// The output: lines are kept here until the client has taken them, so that a client that reads late holds up no call.
pub struct Output<W> {
    output: W,
    pending: Vec<u8>,
    flushed: bool,
    // When the output, with everything taken until then, got a line.
    since: Instant,
}

impl<W: AsyncWrite + Unpin> Output<W> {
    pub fn new(output: W) -> Self {
        Output {
            output,
            pending: Vec::new(),
            flushed: true,
            since: Instant::now(),
        }
    }

    pub fn push(&mut self, line: &str) {
        if self.flushed {
            self.since = Instant::now();
        }
        self.pending.extend_from_slice(line.as_bytes());
        self.flushed = false;
    }

    /// Whether the client has taken everything.
    pub fn idle(&self) -> bool {
        self.flushed
    }

    /// How long ago the first line that is not yet taken was pushed.
    pub(crate) fn unflushed_for(&self) -> Duration {
        self.since.elapsed()
    }

    /// Writes what is kept. It can be dropped while it waits: what is not written stays.
    pub async fn drain(&mut self) -> io::Result<()> {
        while !self.pending.is_empty() {
            let written = self.output.write(&self.pending).await?;
            if written == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            self.pending.drain(..written);
        }
        self.output.flush().await?;
        self.flushed = true;
        Ok(())
    }
}

/// The numbers of the signals that stop a server.
pub type Signals = mpsc::UnboundedReceiver<i32>;

/// SIGTERM, SIGINT and SIGHUP of this process, for `serve` and `serve_all`.
pub fn stop_signals() -> io::Result<Signals> {
    let (send, receive) = mpsc::unbounded_channel();
    for kind in [SignalKind::terminate(), SignalKind::interrupt(), SignalKind::hangup()] {
        let mut stream = signal(kind)?;
        let send = send.clone();
        tokio::spawn(async move {
            // The list of the started programs leaves the signals to the server while it listens.
            let _claim = started::Claim::new();
            while stream.recv().await.is_some() && send.send(kind.as_raw_value()).is_ok() {}
        });
    }
    Ok(receive)
}

/// What stops a server before its input ends: a signal, or a client that is gone. The first one stops the server: the
/// stop turns true, which kills the programs that run here and ends the waits for `ksproxy start`.
pub struct StopSwitch {
    stop: watch::Sender<bool>,
    code: Option<i32>,
    signalled: bool,
}

impl Default for StopSwitch {
    fn default() -> Self {
        StopSwitch {
            stop: watch::channel(false).0,
            code: None,
            signalled: false,
        }
    }
}

impl StopSwitch {
    fn stop(&mut self, code: i32) {
        self.code = Some(code);
        self.stop.send_replace(true);
    }

    /// The stop for the calls.
    pub fn signal(&self) -> watch::Receiver<bool> {
        self.stop.subscribe()
    }

    /// None before a stop, then the exit code.
    pub fn code(&self) -> Option<i32> {
        self.code
    }

    pub fn client_gone(&mut self) {
        if self.code.is_none() {
            self.stop(0);
        }
    }

    /// True for a second signal: nothing is waited for any more.
    pub fn signalled(&mut self, number: i32) -> bool {
        if self.signalled {
            return true;
        }
        self.signalled = true;
        self.stop(128 + number);
        false
    }
}

// The next signal; never when no signal can come.
pub(crate) async fn next_signal(signals: &mut Signals) -> i32 {
    match signals.recv().await {
        Some(number) => number,
        None => std::future::pending().await,
    }
}
