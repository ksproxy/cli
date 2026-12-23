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
use std::fs::File;
use std::io::{self, Read};
use std::mem::ManuallyDrop;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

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
        })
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

// Waits until the input can be read; false when `wake` was closed. Without `wake` it only looks.
fn readable(input: RawFd, wake: Option<&io::PipeReader>) -> bool {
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
        let ready = unsafe { libc::poll(waits.as_mut_ptr(), 2, time) };
        if ready >= 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            let [input, wake] = waits;
            return wake.revents == 0 && input.revents != 0;
        }
    }
}

// One read; empty at the end of the input.
fn read_piece(input: RawFd) -> io::Result<Cleared> {
    // SAFETY: the descriptor stays open while the `Input` lives, and ManuallyDrop never closes it.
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
}

// One reader of the input, while it lives. Nothing changes the modes of the descriptor, which the shell shares.
struct Reader {
    source: Arc<Device>,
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
        let input = source.fd;
        let thread = std::thread::Builder::new().spawn(move || {
            while asked.recv().is_ok() && readable(input, Some(&woken)) {
                let piece = read_piece(input);
                // Another program with the same descriptor may have taken it, or left it non-blocking.
                if piece
                    .as_ref()
                    .is_err_and(|error| error.kind() == io::ErrorKind::WouldBlock)
                {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    continue;
                }
                if send.send(piece).is_err() {
                    return;
                }
            }
        })?;
        Ok(Reader {
            source,
            pieces,
            thread: Some(Thread { ask, wake, thread }),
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
        let Some(Thread { ask, wake, thread }) = self.thread.take() else {
            return Vec::new();
        };
        drop(ask);
        drop(wake);
        thread.join().ok();
        let mut left: Vec<Cleared> = self.left().drain(..).collect();
        while let Ok(piece) = self.pieces.try_recv() {
            left.extend(piece.ok().filter(|piece| !piece.is_empty()));
        }
        // What is still in the terminal would else be a line of the shell.
        let input = self.source.fd;
        let mut taken = 0;
        while is_tty(input) && taken < MOST_LEFT && readable(input, None) {
            match read_piece(input) {
                Ok(piece) if !piece.is_empty() => {
                    taken += piece.len();
                    left.push(piece);
                }
                _ => break,
            }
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
