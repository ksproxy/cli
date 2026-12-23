//! `process.stdout` and `process.stderr`, as start and the commands write them.

#![allow(unsafe_code)]

use std::fs::File;
use std::io::Write;
use std::mem::ManuallyDrop;
use std::os::fd::{FromRawFd, RawFd};
use std::os::unix::fs::MetadataExt;
use std::sync::Arc;

/// One output stream. A test keeps what is written.
pub trait Stream: Send + Sync {
    /// An error is an output that is closed: a run stops at the first one.
    fn write(&self, text: &str) -> std::io::Result<()>;
    fn is_tty(&self) -> bool;
    fn columns(&self) -> Option<u64>;
    fn rows(&self) -> Option<u64>;
    /// The device of a terminal, so that two streams of one terminal share a count of rows; None: its own.
    fn device(&self) -> Option<u64>;
}

#[derive(Clone)]
pub struct Io {
    pub stdout: Arc<dyn Stream>,
    pub stderr: Arc<dyn Stream>,
}

impl Io {
    /// The streams of this process.
    pub fn own() -> Io {
        Io {
            stdout: Arc::new(Descriptor(libc::STDOUT_FILENO)),
            stderr: Arc::new(Descriptor(libc::STDERR_FILENO)),
        }
    }
}

// A stream of the process: written at once, with nothing kept back, as Node writes a terminal and a file. A reader
// that is gone is an error (SIGPIPE is ignored).
struct Descriptor(RawFd);

impl Descriptor {
    // The descriptor as a file that is not closed at its drop.
    fn file(&self) -> ManuallyDrop<File> {
        // SAFETY: the descriptor stays open while the stream is used, and ManuallyDrop never closes it.
        ManuallyDrop::new(unsafe { File::from_raw_fd(self.0) })
    }

    fn size(&self) -> Option<libc::winsize> {
        // SAFETY: winsize is a plain C struct; all zeros is a value of it.
        let mut size: libc::winsize = unsafe { std::mem::zeroed() };
        // SAFETY: the ioctl writes into the struct that the pointer names, and fails for what is no terminal.
        let failed = unsafe { libc::ioctl(self.0, libc::TIOCGWINSZ, &raw mut size) } != 0;
        (!failed).then_some(size)
    }
}

impl Stream for Descriptor {
    fn write(&self, text: &str) -> std::io::Result<()> {
        self.file().write_all(text.as_bytes())
    }

    fn is_tty(&self) -> bool {
        // SAFETY: isatty only asks about a descriptor.
        unsafe { libc::isatty(self.0) == 1 }
    }

    fn columns(&self) -> Option<u64> {
        self.size().map(|size| u64::from(size.ws_col))
    }

    fn rows(&self) -> Option<u64> {
        self.size().map(|size| u64::from(size.ws_row))
    }

    fn device(&self) -> Option<u64> {
        if !self.is_tty() {
            return None;
        }
        self.file().metadata().ok().map(|about| about.rdev())
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Read;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    use super::*;

    fn terminal(columns: u16, rows: u16) -> (File, OwnedFd) {
        let (mut own, mut other) = (0, 0);
        let null = std::ptr::null_mut();
        // SAFETY: openpty writes the two descriptors, and takes null for a name, modes and a size.
        let failed = unsafe { libc::openpty(&raw mut own, &raw mut other, null, null.cast(), null.cast()) };
        assert_eq!(failed, 0, "a terminal");
        // SAFETY: both are new descriptors that nothing else owns.
        let (screen, side) = unsafe { (File::from_raw_fd(own), OwnedFd::from_raw_fd(other)) };
        // SAFETY: winsize is a plain C struct; all zeros is a value of it.
        let mut size: libc::winsize = unsafe { std::mem::zeroed() };
        size.ws_col = columns;
        size.ws_row = rows;
        // SAFETY: the ioctl reads the struct that the pointer names.
        assert_eq!(
            unsafe { libc::ioctl(side.as_raw_fd(), libc::TIOCSWINSZ, &raw const size) },
            0
        );
        (screen, side)
    }

    #[test]
    fn a_terminal_tells_its_size_and_its_device() {
        let (mut screen, side) = terminal(101, 37);
        let other = side.try_clone().expect("the terminal");
        let (one, two) = (Descriptor(side.as_raw_fd()), Descriptor(other.as_raw_fd()));
        assert!(one.is_tty());
        assert_eq!((one.columns(), one.rows()), (Some(101), Some(37)));
        assert!(one.device().is_some());
        assert_eq!(one.device(), two.device(), "one terminal");
        let (_other_screen, third) = terminal(80, 24);
        assert_ne!(one.device(), Descriptor(third.as_raw_fd()).device());
        one.write("web1 up").expect("written");
        let mut shown = [0; 16];
        let length = screen.read(&mut shown).expect("read");
        assert_eq!(&shown[..length], b"web1 up");
        // SAFETY: tcflush only takes a descriptor. A Mac waits at the close for what was not read.
        unsafe { libc::tcflush(side.as_raw_fd(), libc::TCIOFLUSH) };
    }

    #[test]
    fn a_pipe_is_no_terminal_and_a_closed_one_is_an_error() {
        let (read, write) = std::io::pipe().expect("a pipe");
        let stream = Descriptor(write.as_raw_fd());
        assert!(!stream.is_tty());
        assert_eq!((stream.columns(), stream.rows(), stream.device()), (None, None, None));
        stream.write("one\n").expect("written");
        let mut read = read;
        let mut got = [0; 8];
        assert_eq!(read.read(&mut got).expect("read"), 4);
        drop(read);
        assert!(stream.write("two\n").is_err());
    }

    #[test]
    fn the_own_streams_are_those_of_the_process() {
        let io = Io::own();
        // SAFETY: isatty only asks about a descriptor.
        let tty = |fd| unsafe { libc::isatty(fd) == 1 };
        assert_eq!(io.stdout.is_tty(), tty(1));
        assert_eq!(io.stderr.is_tty(), tty(2));
        io.stderr.write("").expect("written");
    }
}
