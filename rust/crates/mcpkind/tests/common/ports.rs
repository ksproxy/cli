//! Ports for the tests of one program, also when several copies of it run at once.

use std::fs::{File, OpenOptions};
use std::net::TcpStream;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

const BLOCK: usize = 100;

/// A block of ports that no other running test program has: the lock of its file is held while this one lives. The
/// system lets it go at the end, and a program that is started does not get the file.
fn claim(first: usize) -> (File, usize) {
    for base in (first..(first + 8_000).min(32_700)).step_by(BLOCK) {
        let path = format!("/tmp/ksp-mcpkind-test-ports-{base}");
        let made = OpenOptions::new().create(true).truncate(false).write(true).open(&path);
        // The file of a run of another user cannot be written: it is locked all the same, by reading.
        let file = made.or_else(|_| File::open(&path));
        if let Ok(file) = file
            && file.try_lock().is_ok()
        {
            return (file, base);
        }
    }
    panic!("no block of ports is free");
}

/// A port from `first` on that nothing listens on, given to one test once. It is below the ports that the system gives
/// by itself.
pub fn free_port(first: usize) -> u16 {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    static CLAIMED: OnceLock<(File, usize)> = OnceLock::new();
    let base = CLAIMED.get_or_init(|| claim(first)).1;
    loop {
        let offset = NEXT.fetch_add(1, Ordering::SeqCst);
        assert!(offset < BLOCK, "the block of ports is used up");
        let port = u16::try_from(base + offset).expect("a port");
        if TcpStream::connect(("127.0.0.1", port)).is_err() {
            return port;
        }
    }
}
