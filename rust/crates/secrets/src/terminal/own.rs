//! The streams and signals of this process.

use super::{Call, Console, Keys};
use crate::cleared::{Cleared, clear};
use ksp_base::started::{Claim, RawMode};
use ksp_base::traits::Boxed;
use std::any::Any;
use std::fs::File;
use std::io::{self, Read, Write};
use std::mem::ManuallyDrop;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::thread::JoinHandle;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;

pub struct Own {
    pub input: RawFd,
    pub output: RawFd,
    pub interrupt: Call,
}

impl Own {
    pub fn new(interrupt: Call) -> Self {
        Own {
            input: libc::STDIN_FILENO,
            output: libc::STDERR_FILENO,
            interrupt,
        }
    }
}

// A descriptor of the process as a file that is not closed at its drop.
fn borrowed(descriptor: RawFd) -> ManuallyDrop<File> {
    // SAFETY: the descriptor stays open while ksproxy runs, and ManuallyDrop never closes it.
    ManuallyDrop::new(unsafe { File::from_raw_fd(descriptor) })
}

impl Console for Own {
    fn is_terminal(&self) -> bool {
        // SAFETY: isatty only asks about a descriptor.
        unsafe { libc::isatty(self.input) == 1 }
    }

    fn raw(&self) -> io::Result<Box<dyn Any + Send>> {
        Ok(Box::new(RawMode::enter(self.input)?))
    }

    fn keys(&self) -> io::Result<Box<dyn Keys>> {
        Ok(Box::new(Reader::start(self.input)?))
    }

    fn write(&self, text: &str) {
        borrowed(self.output).write_all(text.as_bytes()).ok();
    }

    fn interrupt(&self) {
        (self.interrupt)();
    }

    fn hung_up(&self) -> Boxed<'_, ()> {
        // The list of the started programs leaves the two signals to the question while it is open.
        let claim = Claim::new();
        let signals = signal(SignalKind::terminate()).and_then(|term| Ok((term, signal(SignalKind::hangup())?)));
        Box::pin(async move {
            let _claim = claim;
            match signals {
                Ok((mut term, mut hup)) => tokio::select! {
                    _ = term.recv() => {}
                    _ = hup.recv() => {}
                },
                Err(_) => std::future::pending().await,
            }
        })
    }
}

// Waits until the input can be read; false when `wake` was closed. With `wait` false it only looks.
fn readable(input: RawFd, wake: Option<&io::PipeReader>, wait: bool) -> bool {
    let poll_of = |fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // A negative descriptor is passed over.
    let mut waits = [poll_of(input), poll_of(wake.map_or(-1, AsRawFd::as_raw_fd))];
    loop {
        // SAFETY: poll reads and writes the two structs that the pointer and the length name.
        let ready = unsafe { libc::poll(waits.as_mut_ptr(), 2, if wait { -1 } else { 0 }) };
        if ready >= 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            let [input, wake] = waits;
            return wake.revents == 0 && input.revents != 0;
        }
    }
}

fn read_piece(input: RawFd) -> io::Result<Cleared> {
    let mut piece = [0_u8; 4096];
    let read = borrowed(input).read(&mut piece);
    let bytes = read.map(|length| Cleared::new(piece.get(..length).unwrap_or_default().to_vec()));
    clear(&mut piece);
    bytes
}

// The input, read by a thread of its own: a read of a terminal cannot be given up, so the thread waits for the input and
// for `wake` at once and reads only what is there. Nothing changes the modes of the descriptor, which the shell shares.
pub(super) struct Reader {
    input: RawFd,
    pieces: mpsc::UnboundedReceiver<io::Result<Cleared>>,
    // Closed to end the thread.
    pub(super) wake: Option<io::PipeWriter>,
    pub(super) thread: Option<JoinHandle<()>>,
}

impl Reader {
    pub(super) fn start(input: RawFd) -> io::Result<Self> {
        let (send, pieces) = mpsc::unbounded_channel();
        let (woken, wake) = io::pipe()?;
        let thread = std::thread::Builder::new().spawn(move || {
            while readable(input, Some(&woken), true) {
                let piece = read_piece(input);
                let more = piece.as_ref().is_ok_and(|piece| !piece.is_empty());
                if send.send(piece).is_err() || !more {
                    return;
                }
            }
        })?;
        Ok(Reader {
            input,
            pieces,
            wake: Some(wake),
            thread: Some(thread),
        })
    }
}

impl Keys for Reader {
    fn next(&mut self) -> Boxed<'_, io::Result<Cleared>> {
        Box::pin(async {
            // A thread that ended told the end of the input.
            let ended = || Ok(Cleared::new(Vec::new()));
            self.pieces.recv().await.unwrap_or_else(ended)
        })
    }

    fn end(&mut self) -> Vec<Cleared> {
        drop(self.wake.take());
        let Some(thread) = self.thread.take() else {
            return Vec::new();
        };
        thread.join().ok();
        let mut left = Vec::new();
        while let Ok(piece) = self.pieces.try_recv() {
            left.extend(piece);
        }
        // What the thread had not read yet: it would else be a line of the shell.
        while readable(self.input, None, false) {
            match read_piece(self.input) {
                Ok(piece) if !piece.is_empty() => left.push(piece),
                _ => break,
            }
        }
        left
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.end();
    }
}
