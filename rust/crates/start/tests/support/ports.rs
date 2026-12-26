//! Ports that a test picks, frees and only later gives to the program. A port that the system chose itself (port 0) can
//! go to another test meanwhile, to its listener or to one of its connections, and the program then finds it taken. So
//! these are below the ports that the system hands out (from 32768 on Linux, from 49152 on a Mac), and each is claimed
//! with a lock on a file until this test program ends, so that no other test gets it, also not one of another run.

#![allow(dead_code)]

use std::fs::{File, OpenOptions, Permissions};
use std::io::ErrorKind;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const FIRST: u32 = 20000;
const COUNT: u32 = 12000;
// The ports are claimed a block at a time, with one lock file, so that a program with many ports does not hold a
// descriptor for each: under a low limit of open files they would take most of it.
const BLOCK: u32 = 100;

// The block that ports come from now, and the next in it. Its lock and those of the blocks before are held until this
// program ends.
struct Claimed {
    locks: Vec<File>,
    next: u32,
    end: u32,
}

static CLAIMED: Mutex<Claimed> = Mutex::new(Claimed {
    locks: Vec::new(),
    next: 0,
    end: 0,
});

pub fn free_port() -> u16 {
    let mut claimed = CLAIMED.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        while claimed.next < claimed.end {
            let port = u16::try_from(claimed.next).expect("a port");
            claimed.next += 1;
            if nobody_listens(port) {
                return port;
            }
        }
        claim(&mut claimed);
    }
}

// Whether nothing else of this machine listens at it. Asked by a connection, never by listening there for a moment: a
// child that another thread forks in that moment holds the listening socket until it becomes its program, and the port
// stays taken until then.
fn nobody_listens(port: u16) -> bool {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let asked = TcpStream::connect_timeout(&address, Duration::from_secs(1));
    matches!(asked, Err(error) if error.kind() == ErrorKind::ConnectionRefused)
}

// Locks a block that no other program holds, and no other copy of this file in this program.
fn claim(claimed: &mut Claimed) {
    let blocks = COUNT / BLOCK;
    for step in 0..blocks {
        // Programs that run at the same time begin at places far from each other.
        let at = std::process::id().wrapping_mul(37).wrapping_add(step) % blocks;
        let first = FIRST + at * BLOCK;
        // `/tmp` itself and not TMPDIR, which every user of a Mac has as a folder of their own: two programs of one
        // machine must name the same file.
        let Some(lock) = lock_block(&format!("/tmp/ksp-test-ports-{first}")) else {
            continue;
        };
        claimed.locks.push(lock);
        (claimed.next, claimed.end) = (first, first + BLOCK);
        return;
    }
    panic!("no free ports from {FIRST} on");
}

/// The lock on this file, which is made when it is not there; None while another holds it. The file stays after the
/// run, and whoever runs the tests next may be another user: who cannot write it locks it all the same, by reading.
pub fn lock_block(path: &str) -> Option<File> {
    let made = OpenOptions::new().read(true).append(true).create(true).open(path);
    if let Ok(file) = &made {
        // Also under a umask that lets no other read it. Refused for the file of another, which needs none of this.
        let _ = file.set_permissions(Permissions::from_mode(0o644));
    }
    // Also where the system refuses to open the file of another with a wish to make it (Linux, in `/tmp`).
    let file = made.or_else(|_| File::open(path)).ok()?;
    // SAFETY: flock takes a number and a flag; the descriptor is open.
    (unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0).then_some(file)
}

/// A listener at a port whose last holder has just closed it. A child that another thread started just before that may
/// hold the socket a moment longer, until it has become its program.
pub fn once_free(port: u16) -> TcpListener {
    let began = Instant::now();
    loop {
        match TcpListener::bind(("127.0.0.1", port)) {
            Ok(listener) => return listener,
            Err(error) => assert!(began.elapsed() < Duration::from_secs(10), "{port} stays taken: {error}"),
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Waits until nothing answers at a port whose listener has just been closed. A child that another thread started just
/// before that may hold the socket a moment longer, until it has become its program, and a connection still gets in. Only
/// for a port of `free_port`: one that the system chose can go to another test at once.
pub fn once_closed(port: u16) {
    let began = Instant::now();
    while !nobody_listens(port) {
        assert!(began.elapsed() < Duration::from_secs(10), "{port} still answers");
        std::thread::sleep(Duration::from_millis(10));
    }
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

// A stream socket that has no peer and a local port is a listener, or one that is bound and about to listen. Not asked
// with SO_ACCEPTCONN, which macOS does not answer.
fn listens_at(fd: i32, port: u16) -> bool {
    let mut kind: libc::c_int = 0;
    let mut length = libc::socklen_t::try_from(size_of::<libc::c_int>()).expect("a size");
    // SAFETY: the value and its length are those of a number, and a descriptor that is none is only refused.
    let asked = unsafe {
        let value = (&raw mut kind).cast();
        libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_TYPE, value, &raw mut length)
    };
    if asked != 0 || kind != libc::SOCK_STREAM {
        return false;
    }
    // SAFETY: zeros are a whole address, and the system writes at most its length.
    let mut peer: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
    let mut length = libc::socklen_t::try_from(size_of_val(&peer)).expect("a size");
    // SAFETY: as above.
    if unsafe { libc::getpeername(fd, (&raw mut peer).cast(), &raw mut length) } == 0 {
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
