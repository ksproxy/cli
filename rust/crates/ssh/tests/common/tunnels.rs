//! What the tests of the tunnels use: a service on a loopback port, and the stand-in ssh with a relay to it.

#![allow(dead_code)]

use super::world::Fake;
use ksp_base::js;
use ksp_base::session::pid_gone;
use ksp_ssh::tunnel::stream_args;
use std::fs;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::fd::FromRawFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// Runs this test program as the relay in place of the stand-in ssh, with the same pid. A test program writes to its
/// standard output, so that of the relay goes to another descriptor.
const RELAY: &str = "exec 3>&1 >/dev/null; exec \"$KSPROXY_FAKE_PROGRAM\" --exact relay_process --nocapture";
/// The same, but it stays after both its sides ended.
pub const LINGER: &str = "KSP_TEST_LINGER=1; export KSP_TEST_LINGER; exec 3>&1 >/dev/null; exec \"$KSPROXY_FAKE_PROGRAM\" --exact relay_process --nocapture";

/// The body of the test `relay_process`: nothing in a run of the tests; when a stand-in ssh started it, what `ssh -W`
/// does: its standard input to the port, what comes back to its output, each end passed on, and its end after both.
pub fn relay_process() {
    let env = ksp_base::Env::from_process();
    let Some(port) = env.get("KSPROXY_FAKE_PORT").and_then(|port| port.parse::<u16>().ok()) else {
        return;
    };
    let mut service = std::net::TcpStream::connect(("127.0.0.1", port)).expect("the service");
    let mut to = service.try_clone().expect("the service");
    let writer = std::thread::spawn(move || {
        // SAFETY: the standard input of this process, which nothing else of it reads.
        let mut input = unsafe { fs::File::from_raw_fd(0) };
        // Not `io::copy`: its splice holds the lock of the pipe while the socket is full, so that a write to the pipe
        // waits, whatever its mode. ssh reads and writes.
        pass(&mut input, &mut to);
        to.shutdown(Shutdown::Write).ok();
    });
    // SAFETY: the shell that became this process opened it, and nothing else of it uses it.
    let mut output = unsafe { fs::File::from_raw_fd(3) };
    pass(&mut service, &mut output);
    drop(output);
    writer.join().expect("the input");
    while env.contains_key("KSP_TEST_LINGER") {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    ksp_base::started::exit(0);
}

fn pass(from: &mut impl Read, to: &mut impl Write) {
    let mut chunk = [0u8; 65536];
    while let Ok(size @ 1..) = from.read(&mut chunk) {
        if to.write_all(&chunk[..size]).is_err() {
            return;
        }
    }
}

/// A service on a loopback port, which counts its open connections.
pub struct Service {
    pub port: u16,
    pub open: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

impl Service {
    pub async fn new<F>(handler: impl Fn(TcpStream) -> F + Send + 'static) -> Self
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("a port");
        let port = listener.local_addr().expect("a port").port();
        let open: Arc<AtomicUsize> = Arc::default();
        let count = open.clone();
        let task = tokio::spawn(async move {
            loop {
                let (socket, _) = listener.accept().await.expect("a connection");
                count.fetch_add(1, Ordering::SeqCst);
                let (work, count) = (handler(socket), count.clone());
                tokio::spawn(async move {
                    work.await;
                    count.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        Service { port, open, task }
    }

    /// Gives back what it gets.
    pub async fn echo() -> Self {
        Self::new(|mut socket| async move {
            let (mut from, mut to) = socket.split();
            tokio::io::copy(&mut from, &mut to).await.ok();
            to.shutdown().await.ok();
        })
        .await
    }

    /// Never answers, and ends its side when the other side ends, as a database does.
    pub async fn quiet() -> Self {
        Self::new(|mut socket| async move {
            let mut rest = Vec::new();
            socket.read_to_end(&mut rest).await.ok();
        })
        .await
    }

    pub fn open(&self) -> usize {
        self.open.load(Ordering::SeqCst)
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A stand-in ssh whose streams go to the service, with the socket of a shared connection.
pub fn streams(service: Option<&Service>, settings: &[(&str, &str)]) -> Fake {
    let mut fake = Fake::new(&[]);
    fake.set("STREAM", RELAY);
    let own = std::env::current_exe().expect("this program");
    fake.set("PROGRAM", own.to_str().expect("UTF-8"));
    fake.set("PIDLOG", &fake.dir.at("pids"));
    fake.env.insert("KSPROXY_STATE_DIR".into(), fake.dir.path.clone());
    if let Some(service) = service {
        fake.set("PORT", &service.port.to_string());
    }
    for (name, value) in settings {
        fake.set(name, value);
    }
    fs::write(&fake.socket, "").expect("the socket");
    fake
}

/// The words of a stream over the socket of the stand-in.
pub fn words(fake: &Fake, jumps: &[&str]) -> Vec<String> {
    let jumps: Vec<String> = jumps.iter().map(|jump| (*jump).to_owned()).collect();
    stream_args(&fake.socket, &jumps, "db1:5432").expect("the words")
}

/// The pids of the ssh that ran a stream or a run, or a -M that waited.
pub fn pids(fake: &Fake) -> Vec<i32> {
    let log = fs::read_to_string(fake.dir.at("pids")).unwrap_or_default();
    log.lines().map(|pid| pid.parse().expect("a pid")).collect()
}

pub fn all_gone(fake: &Fake) -> bool {
    pids(fake).into_iter().all(pid_gone)
}

/// Bytes that repeat only after a long time.
pub fn many_bytes() -> Vec<u8> {
    let mut state = 7u32;
    let next = |_| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8
    };
    (0..1024 * 1024).map(next).collect()
}

/// A hash that is none: the real one waits for its package.
pub fn stand_in_hash(data: &[u8]) -> Result<[u8; 32], &'static str> {
    let step = |hash: u32, byte: &u8| (hash ^ u32::from(*byte)).wrapping_mul(16_777_619);
    let hash = data.iter().fold(2_166_136_261, step).to_be_bytes();
    Ok(std::array::from_fn(|i| hash[i % 4]))
}

/// The lines of the log that are JSON or not are of no use here: the last call of the stand-in.
pub fn last_call(fake: &Fake) -> Vec<String> {
    fake.calls().pop().unwrap_or_default()
}

pub fn text(bytes: &[u8]) -> &str {
    js::trim(std::str::from_utf8(bytes).expect("UTF-8"))
}
