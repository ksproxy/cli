//! The streams and signals of this process.

use super::{Call, Console, Keys};
use crate::cleared::{Cleared, clear};
use ksp_base::started::{Claim, RawMode};
use ksp_base::traits::Boxed;
use std::any::Any;
use std::ffi::{CStr, OsStr};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::mem::ManuallyDrop;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;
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

// How long the end of a reader waits for a thread, or a read, that can stand in a read: only where the descriptor of the
// input itself is read, which blocks, and another program that reads it too took what was there.
const STUCK: Duration = Duration::from_millis(200);

// What a reader reads from: the terminal of the input opened once more, else the descriptor of the input itself.
struct Line {
    own: Option<File>,
    input: RawFd,
}

impl Line {
    fn new(input: RawFd) -> Line {
        Line {
            own: open_again(input),
            input,
        }
    }

    fn fd(&self) -> RawFd {
        self.own.as_ref().map_or(self.input, AsRawFd::as_raw_fd)
    }
}

// The terminal of `input` opened once more, not blocking, as libuv does: the description that the shell shares stays as
// it is, and a read of this one never waits, also when another program took what was there. None for what is no
// terminal or cannot be opened so (no /dev, as in some containers).
fn open_again(input: RawFd) -> Option<File> {
    let mut name = [0_u8; 1024];
    // SAFETY: ttyname_r writes at most the length of the name into it, and fails for what is no terminal.
    if unsafe { libc::ttyname_r(input, name.as_mut_ptr().cast(), name.len()) } != 0 {
        return None;
    }
    let name = CStr::from_bytes_until_nul(&name).ok()?.to_bytes();
    // The other side of a terminal: opening it makes a new terminal.
    if name.ends_with(b"ptmx") {
        return None;
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
        .open(OsStr::from_bytes(name))
        .ok()?;
    // SAFETY: the descriptor stays open while ksproxy runs, and ManuallyDrop never closes it.
    let input = ManuallyDrop::new(unsafe { File::from_raw_fd(input) });
    let same = file.metadata().ok()?.rdev() == input.metadata().ok()?.rdev();
    same.then_some(file)
}

#[derive(Debug, PartialEq, Eq)]
enum Ready {
    // There is something to read, or the input ended.
    Read,
    // Nothing is there, or `wake` was closed.
    No,
    // The system cannot wait for this descriptor (a Mac and /dev/tty itself): only the read itself tells.
    Unknown,
}

// Waits until the input can be read, or until `wake` is closed. Without `wake` it only looks.
fn ready(input: RawFd, wake: Option<&io::PipeReader>) -> Ready {
    let poll_of = |fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // A negative descriptor is passed over.
    let mut waits = [poll_of(input), poll_of(wake.map_or(-1, AsRawFd::as_raw_fd))];
    let time = if wake.is_some() { -1 } else { 0 };
    loop {
        // SAFETY: poll reads and writes the two structs that the pointer and the length name.
        let found = unsafe { libc::poll(waits.as_mut_ptr(), 2, time) };
        if found >= 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            let [input, wake] = waits;
            return if wake.revents != 0 {
                Ready::No
            } else if input.revents & (libc::POLLIN | libc::POLLHUP) != 0 {
                Ready::Read
            } else if input.revents & (libc::POLLERR | libc::POLLNVAL) != 0 {
                Ready::Unknown
            } else {
                Ready::No
            };
        }
    }
}

fn would_block(piece: &io::Result<Cleared>) -> bool {
    piece
        .as_ref()
        .is_err_and(|error| error.kind() == io::ErrorKind::WouldBlock)
}

// One read. A descriptor that blocks is read by one reader of this process at a time, which looks again first: else the
// one that was second would stand in its read until the next key. None when another reader has its turn or took what
// was there.
fn read_in_turn(line: &Line) -> Option<io::Result<Cleared>> {
    let fd = line.fd();
    if line.own.is_some() {
        return Some(read_piece(fd));
    }
    // The descriptors that are being read. Nobody waits for one, so that a read that stands holds no other reader.
    static READING: Mutex<Vec<RawFd>> = Mutex::new(Vec::new());
    let reading = || READING.lock().unwrap_or_else(PoisonError::into_inner);
    {
        let mut held = reading();
        if held.contains(&fd) {
            return None;
        }
        held.push(fd);
    }
    let piece = (ready(fd, None) != Ready::No).then(|| read_piece(fd));
    reading().retain(|&held| held != fd);
    piece
}

// Waits for the thread of a reader, which tells its end by dropping the other side of `ended`.
fn finish(line: &Line, thread: JoinHandle<()>, ended: &std::sync::mpsc::Receiver<()>) {
    let stuck = line.own.is_none() && ended.recv_timeout(STUCK) == Err(RecvTimeoutError::Timeout);
    // A thread that stands in a read is left: it takes one more piece, which is lost, and ends.
    if !stuck {
        thread.join().ok();
    }
}

// What is still to read at once, at most `most` bytes.
fn drain(line: Arc<Line>, most: usize) -> Vec<Cleared> {
    fn pieces(line: &Line, most: usize, mut each: impl FnMut(Cleared) -> bool) {
        let mut taken = 0;
        while taken < most && ready(line.fd(), None) == Ready::Read {
            match read_in_turn(line) {
                Some(Ok(piece)) if !piece.is_empty() => {
                    taken += piece.len();
                    if !each(piece) {
                        return;
                    }
                }
                _ => return,
            }
        }
    }
    let mut left = Vec::new();
    if line.own.is_some() {
        pieces(&line, most, |piece| {
            left.push(piece);
            true
        });
        return left;
    }
    // The read of a blocking descriptor can wait, when another program takes what was there: in a thread, with a limit.
    let (send, got) = std::sync::mpsc::channel();
    let thread = std::thread::Builder::new().spawn(move || pieces(&line, most, |piece| send.send(piece).is_ok()));
    if thread.is_ok() {
        while let Ok(piece) = got.recv_timeout(STUCK) {
            left.push(piece);
        }
    }
    left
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
    line: Arc<Line>,
    pieces: mpsc::UnboundedReceiver<io::Result<Cleared>>,
    // Closed to end the thread.
    pub(super) wake: Option<io::PipeWriter>,
    pub(super) thread: Option<JoinHandle<()>>,
    // Disconnected once the thread ended.
    ended: std::sync::mpsc::Receiver<()>,
}

impl Reader {
    pub(super) fn start(input: RawFd) -> io::Result<Self> {
        let (send, pieces) = mpsc::unbounded_channel();
        let (woken, wake) = io::pipe()?;
        let line = Arc::new(Line::new(input));
        let (alive, ended) = std::sync::mpsc::channel::<()>();
        let read_from = line.clone();
        let thread = std::thread::Builder::new().spawn(move || {
            let _alive = alive;
            let input = read_from.fd();
            while ready(input, Some(&woken)) != Ready::No {
                // Another program or reader that reads the terminal can have taken it: wait again.
                let Some(piece) = read_in_turn(&read_from).filter(|piece| !would_block(piece)) else {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                };
                let more = piece.as_ref().is_ok_and(|piece| !piece.is_empty());
                if send.send(piece).is_err() || !more {
                    return;
                }
            }
        })?;
        Ok(Reader {
            line,
            pieces,
            wake: Some(wake),
            thread: Some(thread),
            ended,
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
        finish(&self.line, thread, &self.ended);
        let mut left = Vec::new();
        while let Ok(piece) = self.pieces.try_recv() {
            left.extend(piece);
        }
        // What the thread had not read yet: it would else be a line of the shell.
        left.extend(drain(self.line.clone(), usize::MAX));
        left
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.end();
    }
}
