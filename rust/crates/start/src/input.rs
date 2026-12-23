//! Standard input. The picker (ksp-inventory), the questions (ksp-secrets) and the full screen read it, one after the
//! other: **one** reader owns it, so that no typed key is lost between them and none is left for the shell. A command
//! makes one `Input` and every reader of it comes from there; none uses `Terminal::new` or `select::checkbox`.
//!
//! The descriptor is read **only while a `Chunks` or a `Keys` lives**: else the keys of an ssh or of a credential command
//! that asks on the same terminal would be taken from it. A `Chunks` takes one piece at a time from the `Input`, and what a
//! reader leaves goes back to it, for the next one. What is still unread is taken from the terminal **at the end of a
//! reader** only: what is typed while none lives is the shell's, as with Node.

#![allow(unsafe_code)]

use std::any::Any;
use std::collections::VecDeque;
use std::ffi::{CStr, OsStr};
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::mem::ManuallyDrop;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use ksp_base::started::{Claim, RawMode};
use ksp_base::traits::{Boxed, OwnerTerminal};
use ksp_inventory::select::{Chunks, Source};
use ksp_secrets::cleared::Cleared;
use ksp_secrets::terminal::{Console, Keys, Terminal};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;

use crate::io::{Io, Stream};

/// `interrupt` of a terminal: what a Ctrl-C at a question does to the program.
pub type Interrupt = Arc<dyn Fn() + Send + Sync>;

// The most that is taken from a terminal at the end of a reader: a terminal that never stops is left alone.
const MOST_LEFT: usize = 1 << 20;

struct Device {
    fd: RawFd,
    // What a reader took and did not use; the next one reads it first.
    left: Mutex<VecDeque<Cleared>>,
}

/// **Drop** of the last clone reads nothing: each reader ended its own reading.
#[derive(Clone)]
pub struct Input(Arc<Device>);

impl Input {
    pub fn own() -> Input {
        Input::from_fd(libc::STDIN_FILENO)
    }

    /// An input on another descriptor, which stays open while the `Input` lives: the tests give a pipe or a terminal of
    /// their own.
    pub fn from_fd(fd: RawFd) -> Input {
        Input(Arc::new(Device {
            fd,
            left: Mutex::default(),
        }))
    }

    pub fn is_tty(&self) -> bool {
        is_tty(self.0.fd)
    }

    /// Raw mode of the terminal of the input, which the guard takes back.
    pub(crate) fn raw(&self) -> io::Result<Box<dyn Any + Send>> {
        Ok(Box::new(RawMode::enter(self.0.fd)?))
    }

    /// The console of this input, for `Terminal::with`; its prompts go to `io.stderr`.
    pub fn console(&self, io: &Io, interrupt: Interrupt) -> Arc<dyn Console> {
        Arc::new(OfInput {
            input: self.clone(),
            screen: io.stderr.clone(),
            interrupt,
            stopped_by_owner: false,
        })
    }

    /// The console of the terminal of `start`, which calls `stop` of it at SIGTERM and SIGHUP: a question ends by that
    /// stop, when `start` has heard the signal, and never before. In Node every listener of a signal has run before what
    /// asked goes on.
    pub fn console_of_start(&self, io: &Io, interrupt: Interrupt) -> Arc<dyn Console> {
        Arc::new(OfInput {
            input: self.clone(),
            screen: io.stderr.clone(),
            interrupt,
            stopped_by_owner: true,
        })
    }

    /// `makeTerminal` of `start`, with `console_of_start`.
    pub fn terminal_of_start(&self, io: &Io, interrupt: Interrupt) -> Arc<dyn OwnerTerminal> {
        Arc::new(Terminal::with(self.console_of_start(io, interrupt)))
    }

    /// `makeTerminal`: `Terminal::with(self.console(io, interrupt))`.
    pub fn terminal(&self, io: &Io, interrupt: Interrupt) -> Arc<dyn OwnerTerminal> {
        Arc::new(Terminal::with(self.console(io, interrupt)))
    }

    /// The pieces as `raw_checkbox` and `line_checkbox` take them.
    pub fn chunks(&self) -> Chunks {
        // Without a thread to read with, the picker gets the error of it.
        Chunks::from_source(Box::new(Pieces(Reader::start(self.0.clone()).map_err(Some))))
    }

    /// The pieces as the full screen reads them.
    pub fn keys(&self) -> io::Result<Box<dyn Keys>> {
        Ok(Box::new(Reader::start(self.0.clone())?))
    }
}

fn is_tty(fd: RawFd) -> bool {
    // SAFETY: isatty only asks about a descriptor.
    unsafe { libc::isatty(fd) == 1 }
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

// One read; empty at the end of the input.
fn read_piece(input: RawFd) -> io::Result<Cleared> {
    // SAFETY: the descriptor stays open while the `Input` or the `Line` lives, and ManuallyDrop never closes it.
    let mut input = ManuallyDrop::new(unsafe { File::from_raw_fd(input) });
    let mut piece = [0_u8; 4096];
    let read = input.read(&mut piece);
    let bytes = read.map(|length| Cleared::new(piece.get(..length).unwrap_or_default().to_vec()));
    // What was typed may be a passphrase.
    piece.fill(0);
    std::hint::black_box(&piece);
    bytes
}

// The thread of a reader. A read of a terminal cannot be given up, so it reads only when it is asked and something is
// there, and `wake` ends its wait.
struct Thread {
    ask: std::sync::mpsc::Sender<()>,
    wake: io::PipeWriter,
    thread: JoinHandle<()>,
    // Disconnected once the thread ended.
    ended: std::sync::mpsc::Receiver<()>,
}

// One reader of the input, while it lives. Nothing changes the modes of the descriptor, which the shell shares.
struct Reader {
    source: Arc<Device>,
    line: Arc<Line>,
    pieces: mpsc::UnboundedReceiver<io::Result<Cleared>>,
    thread: Option<Thread>,
    // A piece was asked for and has not come: it is not asked for again.
    asked: bool,
}

impl Reader {
    fn start(source: Arc<Device>) -> io::Result<Reader> {
        let (send, pieces) = mpsc::unbounded_channel();
        let (ask, asked) = std::sync::mpsc::channel::<()>();
        let (woken, wake) = io::pipe()?;
        let line = Arc::new(Line::new(source.fd));
        let (alive, ended) = std::sync::mpsc::channel::<()>();
        let read_from = line.clone();
        let thread = std::thread::Builder::new().spawn(move || {
            let _alive = alive;
            let input = read_from.fd();
            while asked.recv().is_ok() {
                // Until a piece is there: who asked once does not ask again.
                let piece = loop {
                    if ready(input, Some(&woken)) == Ready::No {
                        return;
                    }
                    // Else another program or reader that reads the terminal took it.
                    match read_in_turn(&read_from) {
                        Some(piece) if !would_block(&piece) => break piece,
                        _ => {}
                    }
                    std::thread::sleep(Duration::from_millis(10));
                };
                if send.send(piece).is_err() {
                    return;
                }
            }
        })?;
        Ok(Reader {
            source,
            line,
            pieces,
            thread: Some(Thread {
                ask,
                wake,
                thread,
                ended,
            }),
            asked: false,
        })
    }

    async fn piece(&mut self) -> io::Result<Cleared> {
        if let Some(piece) = self.left().pop_front() {
            return Ok(piece);
        }
        if let Some(thread) = &self.thread
            && !self.asked
        {
            self.asked = thread.ask.send(()).is_ok();
        }
        // A thread that ended reads nothing more: the input ended for this reader.
        let piece = self.pieces.recv().await;
        self.asked = false;
        piece.unwrap_or_else(|| Ok(Cleared::new(Vec::new())))
    }

    fn left(&self) -> std::sync::MutexGuard<'_, VecDeque<Cleared>> {
        self.source.left.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // Ends the reading and gives what was typed and not read. After this nothing reads the input.
    fn stop(&mut self) -> Vec<Cleared> {
        let Some(Thread {
            ask,
            wake,
            thread,
            ended,
        }) = self.thread.take()
        else {
            return Vec::new();
        };
        drop(ask);
        drop(wake);
        finish(&self.line, thread, &ended);
        let mut left: Vec<Cleared> = self.left().drain(..).collect();
        while let Ok(piece) = self.pieces.try_recv() {
            left.extend(piece.ok().filter(|piece| !piece.is_empty()));
        }
        // What is still in the terminal would else be a line of the shell.
        if is_tty(self.line.fd()) {
            left.extend(drain(self.line.clone(), MOST_LEFT));
        }
        left
    }
}

impl Keys for Reader {
    fn next(&mut self) -> Boxed<'_, io::Result<Cleared>> {
        Box::pin(self.piece())
    }

    fn end(&mut self) -> Vec<Cleared> {
        self.stop()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop();
    }
}

// The pieces of a picker. What was read and not taken stays in the `Input`, for the next reader.
struct Pieces(Result<Reader, Option<io::Error>>);

impl Source for Pieces {
    // Cancel safe, as `Reader::piece` is.
    fn next(&mut self) -> Boxed<'_, Option<io::Result<Vec<u8>>>> {
        Box::pin(async {
            match &mut self.0 {
                Ok(reader) => match reader.piece().await {
                    Ok(piece) if piece.is_empty() => None,
                    piece => Some(piece.map(Cleared::into_bytes)),
                },
                Err(error) => error.take().map(Err),
            }
        })
    }
}

impl Drop for Pieces {
    fn drop(&mut self) {
        if let Ok(reader) = &mut self.0 {
            let left = reader.stop();
            reader.left().extend(left);
        }
    }
}

// The streams and signals of a command, as a question of the terminal needs them.
struct OfInput {
    input: Input,
    screen: Arc<dyn Stream>,
    interrupt: Interrupt,
    stopped_by_owner: bool,
}

impl Console for OfInput {
    fn is_terminal(&self) -> bool {
        self.input.is_tty()
    }

    fn raw(&self) -> io::Result<Box<dyn Any + Send>> {
        self.input.raw()
    }

    fn keys(&self) -> io::Result<Box<dyn Keys>> {
        self.input.keys()
    }

    fn write(&self, text: &str) {
        // A screen that is gone is passed over.
        self.screen.write(text).ok();
    }

    fn interrupt(&self) {
        (self.interrupt)();
    }

    fn hung_up(&self) -> Boxed<'_, ()> {
        // The list of the started programs leaves the two signals to the question while it is open.
        let claim = Claim::new();
        if self.stopped_by_owner {
            return Box::pin(async move {
                let _claim = claim;
                std::future::pending().await
            });
        }
        let signals = signal(SignalKind::terminate()).and_then(|term| Ok((term, signal(SignalKind::hangup())?)));
        Box::pin(async move {
            let _claim = claim;
            match signals {
                Ok((mut term, mut hang_up)) => tokio::select! {
                    _ = term.recv() => {}
                    _ = hang_up.recv() => {}
                },
                Err(_) => std::future::pending().await,
            }
        })
    }
}
