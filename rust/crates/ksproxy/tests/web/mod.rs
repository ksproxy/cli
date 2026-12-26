//! What the "Root" tests of the web page share: a world of files with no server behind any of its targets, and `start`
//! in a terminal.

#![allow(dead_code)]

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::fs::File;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_base::{Env, exec, started};

pub const LIMIT: Duration = Duration::from_secs(60);

// A short folder, also on a Mac: the path of a socket has a limit.
pub struct World {
    pub folder: String,
    pub env: Env,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl World {
    // An inventory, and an ssh that only fails: nothing ever connects.
    pub fn new(inventory: &str) -> World {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let folder = format!("/tmp/kswr-{}-{}", tmp_names::tag(), NEXT.fetch_add(1, Ordering::SeqCst));
        std::fs::create_dir_all(format!("{folder}/c")).unwrap();
        std::fs::create_dir_all(format!("{folder}/s")).unwrap();
        std::fs::write(format!("{folder}/c/inventory.json"), inventory).unwrap();
        let ssh = format!("{folder}/ssh");
        std::fs::write(&ssh, "#!/bin/sh\necho 'no server in this test' >&2\nexit 255\n").unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let env: Env = [
            ("PATH", "/usr/bin:/bin".to_owned()),
            ("HOME", folder.clone()),
            ("TERM", "xterm".to_owned()),
            ("KSPROXY_SSH", ssh),
            ("KSPROXY_STATE_DIR", format!("{folder}/s")),
            ("KSPROXY_CONFIG_DIR", format!("{folder}/c")),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        World { folder, env }
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(format!("{}/s/logs/audit.log", self.folder)).unwrap_or_default()
    }
}

// `ksproxy start` with a terminal as its standard error, which is read all the time and emptied before it is closed.
pub struct Start {
    pub child: Child,
    said: Arc<Mutex<Vec<u8>>>,
    reader: Option<std::thread::JoinHandle<()>>,
}

fn terminal() -> (OwnedFd, OwnedFd) {
    let (mut master, mut slave) = (0, 0);
    let mut size = libc::winsize {
        ws_row: 40,
        ws_col: 200,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: openpty writes two descriptors and reads the size; a name and settings are not asked for.
    let made = unsafe {
        libc::openpty(
            &raw mut master,
            &raw mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &raw mut size,
        )
    };
    assert_eq!(made, 0, "no terminal");
    for fd in [master, slave] {
        // SAFETY: fcntl takes numbers; the descriptor is open.
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    // SAFETY: both were just made and nothing else owns them.
    unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) }
}

impl Start {
    pub fn new(world: &World, words: &[&str]) -> Start {
        let (master, slave) = terminal();
        let mut command = exec::command(env!("CARGO_BIN_EXE_ksproxy"), &world.env);
        command.args(words).current_dir(&world.folder);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(slave));
        let child = started::spawn_alone(|| command.spawn()).unwrap();
        drop(command);
        let said = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&said);
        let reader = std::thread::spawn(move || {
            let mut master = File::from(master);
            let mut buffer = [0; 4096];
            while let Ok(read @ 1..) = master.read(&mut buffer) {
                kept.lock().unwrap().extend_from_slice(&buffer[..read]);
            }
        });
        Start {
            child,
            said,
            reader: Some(reader),
        }
    }

    pub fn said(&self) -> String {
        String::from_utf8_lossy(&self.said.lock().unwrap()).into_owned()
    }

    // The port and the key of the page, from the line that names its address.
    pub fn page(&self) -> (u16, String) {
        let at = "http://127.0.0.1:";
        let found = wait(|| {
            let said = self.said();
            let rest = said.split_once(at)?.1.to_owned();
            let (port, rest) = rest.split_once("/#k=")?;
            let key: String = rest.chars().take_while(char::is_ascii_hexdigit).collect();
            (key.len() == 64).then(|| (port.parse().unwrap(), key))
        });
        found.unwrap_or_else(|| panic!("no address: {}", self.said()))
    }

    pub fn stop(&mut self) {
        // SAFETY: kill takes two numbers; the process is the child of this test and was not waited for.
        unsafe { libc::kill(self.child.id().cast_signed(), libc::SIGINT) };
        assert!(
            wait(|| self.child.try_wait().unwrap()).is_some(),
            "start did not end: {}",
            self.said()
        );
    }
}

impl Drop for Start {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        // The reader ends when the last holder of the terminal is gone.
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

// What the check gives, once it gives something.
pub fn wait<T>(mut check: impl FnMut() -> Option<T>) -> Option<T> {
    // By the clock: one check may itself take long.
    let began = std::time::Instant::now();
    loop {
        if let Some(found) = check() {
            return Some(found);
        }
        if began.elapsed() >= LIMIT {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

// How long the page may take until it says what is asked for.
const ANSWER: Duration = Duration::from_secs(20);

// What a request to the page gets, read until it holds `enough`.
/// Waits until the page with this key answers at its port no more. Not until nothing does: the system chose the port and
/// can give it to another test at once, and no other server answers to this key with the headers of the page. A page
/// that listens and does not answer in time is not gone: it hangs.
pub fn gone(port: u16, key: &str) -> bool {
    wait(|| (!answers(port, key)).then_some(())).is_some()
}

fn answers(port: u16, key: &str) -> bool {
    let mut socket = match TcpStream::connect(("127.0.0.1", port)) {
        Ok(socket) => socket,
        // Nothing listens. Any other failure leaves open that something does.
        Err(error) => return error.kind() != std::io::ErrorKind::ConnectionRefused,
    };
    socket.set_read_timeout(Some(ANSWER)).unwrap();
    let text =
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\nConnection: close\r\n\r\n");
    let mut answer = Vec::new();
    // What breaks off is no answer; what came before it still counts.
    if socket.write_all(text.as_bytes()).is_ok()
        && let Err(error) = socket.read_to_end(&mut answer)
        && matches!(
            error.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        )
    {
        return true;
    }
    let answer = String::from_utf8_lossy(&answer);
    answer.starts_with("HTTP/1.1 200") && answer.contains("require-trusted-types-for")
}

pub fn get(port: u16, path: &str, key: &str, enough: &str) -> String {
    let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
    socket.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    let text = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\n\r\n");
    socket.write_all(text.as_bytes()).unwrap();
    let mut got = Vec::new();
    let mut buffer = vec![0; 65536];
    let began = std::time::Instant::now();
    while !String::from_utf8_lossy(&got).contains(enough) {
        let read = match socket.read(&mut buffer) {
            // Nothing for now: a stream stays open and says more when there is more.
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    began.elapsed() < ANSWER,
                    "no {enough} in {ANSWER:?}: {}",
                    String::from_utf8_lossy(&got)
                );
                continue;
            }
            read => read.unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&got))),
        };
        assert!(read > 0, "closed before {enough}: {}", String::from_utf8_lossy(&got));
        got.extend_from_slice(&buffer[..read]);
    }
    String::from_utf8_lossy(&got).into_owned()
}
