//! Ports that a test picks, frees and only later gives to the program. A port that the system chose itself (port 0) can
//! go to another test meanwhile, to its listener or to one of its connections, and the program then finds it taken. So
//! these are below the ports that the system hands out (from 32768 on Linux, from 49152 on a Mac), and each is claimed
//! with a lock on a file until this test program ends, so that no other test gets it, also not one of another run.

#![allow(dead_code)]

use std::fs::{File, OpenOptions};
use std::net::TcpListener;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

const FIRST: u32 = 20000;
const COUNT: u32 = 12000;

// The locks of this program: the system gives each back when the program ends.
static CLAIMED: Mutex<Vec<File>> = Mutex::new(Vec::new());

pub fn free_port() -> u16 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    for _ in 0..COUNT {
        let step = NEXT.fetch_add(1, Ordering::Relaxed);
        // Programs that run at the same time begin at places far from each other.
        let at = std::process::id().wrapping_mul(101).wrapping_add(step) % COUNT;
        let port = u16::try_from(FIRST + at).expect("a port");
        let lock = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(format!("/tmp/ksp-test-port-{port}"));
        let Ok(lock) = lock else { continue };
        // SAFETY: flock takes a number and a flag; the descriptor is open.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            continue;
        }
        // Something else of this machine may listen on it.
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            CLAIMED.lock().unwrap_or_else(PoisonError::into_inner).push(lock);
            return port;
        }
    }
    panic!("no free port from {FIRST} on");
}

pub fn ports(count: usize) -> Vec<u16> {
    (0..count).map(|_| free_port()).collect()
}
