//! What the tests of the input and of the streams share: pipes and terminals of their own.

#![allow(dead_code)]

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::{Arc, Mutex, PoisonError};

use ksp_start::io::{Io, Stream};

/// A stream that keeps what is written.
#[derive(Default)]
pub struct Kept(pub Mutex<String>);

impl Kept {
    pub fn text(&self) -> String {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Stream for Kept {
    fn write(&self, text: &str) -> std::io::Result<()> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push_str(text);
        Ok(())
    }
    fn is_tty(&self) -> bool {
        false
    }
    fn columns(&self) -> Option<u64> {
        None
    }
    fn rows(&self) -> Option<u64> {
        None
    }
    fn device(&self) -> Option<u64> {
        None
    }
}

/// An `Io` with its two streams, to read what was written.
pub fn kept() -> (Io, Arc<Kept>, Arc<Kept>) {
    let (out, err) = (Arc::new(Kept::default()), Arc::new(Kept::default()));
    let io = Io {
        stdout: out.clone(),
        stderr: err.clone(),
    };
    (io, out, err)
}

/// A new terminal: the side of the test, which types and reads the screen, and the side of the program. The third
/// empties the terminal before it is closed, which a Mac needs.
pub fn terminal() -> (File, OwnedFd, Quiet) {
    let (mut own, mut other) = (0, 0);
    let null = std::ptr::null_mut();
    // SAFETY: openpty writes the two descriptors, and takes null for a name, modes and a size.
    let failed = unsafe { libc::openpty(&raw mut own, &raw mut other, null, null.cast(), null.cast()) };
    assert_eq!(failed, 0, "a terminal");
    // SAFETY: both are new descriptors that nothing else owns.
    let (screen, side) = unsafe { (File::from_raw_fd(own), OwnedFd::from_raw_fd(other)) };
    let quiet = Quiet(side.try_clone().expect("the terminal"));
    (screen, side, quiet)
}

pub struct Quiet(OwnedFd);

impl Drop for Quiet {
    fn drop(&mut self) {
        // SAFETY: tcflush only takes a descriptor.
        unsafe { libc::tcflush(self.0.as_raw_fd(), libc::TCIOFLUSH) };
    }
}

/// Whether the descriptor has something to read within `wait` milliseconds.
pub fn readable(fd: RawFd, wait: i32) -> bool {
    let mut asked = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: poll reads and writes the one entry.
    unsafe { libc::poll(&raw mut asked, 1, wait) == 1 }
}

/// What can be read at once; the descriptor has something.
pub fn read_some(fd: &OwnedFd) -> Vec<u8> {
    assert!(readable(fd.as_raw_fd(), 60_000), "something to read");
    let mut file = File::from(fd.try_clone().expect("the descriptor"));
    let mut piece = [0; 4096];
    let length = file.read(&mut piece).expect("read");
    piece[..length].to_vec()
}

/// A pipe: the end that is read, and the end that is written.
pub fn pipe() -> (OwnedFd, File) {
    let (read, write) = std::io::pipe().expect("a pipe");
    (read.into(), File::from(OwnedFd::from(write)))
}

pub fn type_into(to: &mut File, text: &str) {
    to.write_all(text.as_bytes()).expect("written");
}

/// A stream that keeps nothing and fails once it is told to.
#[derive(Default)]
pub struct Broken(std::sync::atomic::AtomicBool);

impl Broken {
    pub fn fail(&self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

impl Stream for Broken {
    fn write(&self, _: &str) -> std::io::Result<()> {
        if self.0.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe));
        }
        Ok(())
    }
    fn is_tty(&self) -> bool {
        false
    }
    fn columns(&self) -> Option<u64> {
        None
    }
    fn rows(&self) -> Option<u64> {
        None
    }
    fn device(&self) -> Option<u64> {
        None
    }
}
