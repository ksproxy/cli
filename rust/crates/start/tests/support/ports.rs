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

/// The sockets with which this program listens at a port that the product chose itself. After a close, "nothing answers
/// there" is not certain, since the system can give the port to another test at once. That these sockets are gone is.
/// On a Mac the system does not number sockets, so there it says that this program listens there no more.
pub struct Listening {
    port: u16,
    sockets: Vec<(u64, u64)>,
}

impl Listening {
    /// The listeners of this program at `port`, which has at least one now.
    pub fn at(port: u16) -> Listening {
        Listening::find(port).unwrap_or_else(|| panic!("nothing of this program listens at {port}"))
    }

    /// The same, or None when they are closed already.
    pub fn find(port: u16) -> Option<Listening> {
        let sockets = listeners(port);
        (!sockets.is_empty()).then_some(Listening { port, sockets })
    }

    /// Whether every one of them is closed.
    pub fn is_shut(&self) -> bool {
        listeners(self.port).iter().all(|one| !self.sockets.contains(one))
    }
}

// The device and file number of each TCP socket of this program that listens at `port`.
fn listeners(port: u16) -> Vec<(u64, u64)> {
    // SAFETY: the system is asked for a number.
    let most = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) }.clamp(1024, 65_536);
    let most = i32::try_from(most).expect("a number of descriptors");
    (0..most).filter(|fd| listens_at(*fd, port)).map(identity).collect()
}

fn listens_at(fd: i32, port: u16) -> bool {
    let mut listening: libc::c_int = 0;
    let mut length = libc::socklen_t::try_from(size_of::<libc::c_int>()).expect("a size");
    // SAFETY: the value and its length are those of a number, and a descriptor that is none is only refused.
    let asked = unsafe {
        let value = (&raw mut listening).cast();
        libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_ACCEPTCONN, value, &raw mut length)
    };
    if asked != 0 || listening == 0 {
        return false;
    }
    // SAFETY: zeros are a whole address, and the system writes at most its length.
    let mut address: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
    let mut length = libc::socklen_t::try_from(size_of_val(&address)).expect("a size");
    // SAFETY: as above.
    if unsafe { libc::getsockname(fd, (&raw mut address).cast(), &raw mut length) } != 0 {
        return false;
    }
    // The port stands at the same place in an address of IPv4 and of IPv6.
    let family = libc::c_int::from(address.ss_family);
    // SAFETY: an address of one of these two families begins as a `sockaddr_in`.
    (family == libc::AF_INET || family == libc::AF_INET6)
        && u16::from_be(unsafe { (*(&raw const address).cast::<libc::sockaddr_in>()).sin_port }) == port
}

fn identity(fd: i32) -> (u64, u64) {
    // SAFETY: zeros are a whole `stat`, which the system fills.
    let mut file: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: the descriptor was a socket a moment ago; one that is closed meanwhile is only refused.
    unsafe { libc::fstat(fd, &raw mut file) };
    #[allow(clippy::unnecessary_cast)]
    (file.st_dev as u64, file.st_ino as u64)
}

pub fn ports(count: usize) -> Vec<u16> {
    (0..count).map(|_| free_port()).collect()
}
