//! What the tests beside Node share: the folders of one run, a version of `start -i` on a terminal of its own, and the
//! masks of what differs from run to run.

#![allow(dead_code)]

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::vt::Vt;
use ksp_base::{Env, exec, js, started};
use ksp_screen::{Screen, ScreenOptions};
use ksp_start::input::Input;
use ksp_start::io::Io;
use ksp_start::many::{Plan, start_many};
use ksp_start::screen_host::ScreenHost;
use ksp_start::signals::ProcessSignals;
use ksp_start::start::{Host, StartOptions, start};
use serde_json::{Value, json};

#[path = "node.rs"]
mod node_beside;

pub const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
// Generous: only so that a fault fails the test instead of hanging it.
pub const DEADLINE: Duration = Duration::from_secs(90);
// A screen that writes nothing for this long is taken as done.
pub const QUIET: Duration = Duration::from_millis(700);
// Says to a process of this test that it is the program.
pub const AS_PROGRAM: &str = "KSC_BESIDE_AS_PROGRAM";

// The process that stands for `ksproxy start -i`: what `cli` of the JavaScript does around `start`.
#[test]
fn as_the_program() {
    let Ok(words) = std::env::var(AS_PROGRAM) else {
        return;
    };
    exec::at_start();
    let mut env = Env::from_process();
    env.remove(AS_PROGRAM);
    let _list = started::open_list(&env).expect("the list");
    // Past what the test harness wrote.
    let mut out = std::io::stdout();
    out.write_all(b"\x1b[3J\x1b[H\x1b[2J")
        .and_then(|()| out.flush())
        .expect("the terminal");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let code = runtime.block_on(program(words == "--all-projects", env));
    runtime.shutdown_timeout(Duration::from_millis(100));
    started::exit(code)
}

async fn program(every_project: bool, env: Env) -> i32 {
    let (io, input) = (Io::own(), Input::own());
    let signals = ProcessSignals::listen().expect("listen");
    let kinds = Arc::new(ksp_kinds::all());
    let (label, serves) = if every_project {
        ("all projects", "--all-projects --all")
    } else {
        ("default", "--all")
    };
    let screen = Arc::new(Screen::new(ScreenOptions {
        io: io.clone(),
        env: env.clone(),
        input: input.clone(),
        signals: signals.clone(),
        label: label.to_owned(),
        several: every_project,
        serves: serves.to_owned(),
        verbose: false,
        kinds: kinds.clone(),
    }));
    let mut host = Host::new(kinds, io.clone(), input, signals);
    host.rows = Some(screen.rows());
    host.terminal = Some(screen.terminal());
    let as_host: Arc<dyn ScreenHost> = screen.clone();
    host.screen = Some(as_host);
    let say = screen.clone();
    ksp_ssh::route_master_stderr(Some(Arc::new(move |line: &str| say.say(line))));
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let done = if every_project {
        let plan = Plan {
            projects: vec![None, Some("shop".to_owned())],
            every_project: true,
            options,
        };
        start_many(plan, env, host).await
    } else {
        start(options, env, host).await
    };
    screen.close();
    ksp_ssh::route_master_stderr(None);
    done.unwrap_or_else(|error| {
        io.stderr.write(&format!("{error}\n")).ok();
        1
    })
}

#[derive(Clone, Copy, PartialEq)]
pub enum Version {
    Node,
    Rust,
}

pub fn node() -> Option<String> {
    node_beside::chosen(&["KSC_NODE"], &format!("{ROOT}/src/cli/cli.js"))
}

// The folders of one run. Both versions get the same path, one after the other.
pub struct World {
    pub dir: PathBuf,
    pub env: Env,
    /// Words of the command line after `--all -i`, for the program and for Node; the test as the program takes none.
    pub words: &'static [&'static str],
}

impl World {
    pub fn new(name: &str, inventory: &Value, shop: bool) -> World {
        let dir = PathBuf::from(format!("/tmp/kscb-{}-{name}", tmp_names::tag()));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(dir.join("c/projects")).expect("the folders");
        let dir = dir.canonicalize().expect("its real path");
        let at = |name: &str| format!("{}/{name}", dir.display());
        fs::write(at("c/inventory.json"), js::stringify(inventory)).expect("the inventory");
        if shop {
            let other =
                json!({ "targets": { "ssh": [{ "name": "shop1", "host": "shop1.example.com", "allow": ["ls"] }] } });
            fs::write(at("c/projects/shop.json"), js::stringify(&other)).expect("the inventory");
        }
        // The font of the icons is there already, so that Node writes nothing and says nothing about it: the program
        // here has no command line, and so no `beforeOpen` to install it.
        let font = fs::read(format!("{ROOT}/src/start-screen/icons.ttf")).expect("the font");
        for fonts in [".local/share/fonts", "Library/Fonts"] {
            fs::create_dir_all(at(fonts)).expect("the folder of the fonts");
            fs::write(at(&format!("{fonts}/ksproxy-icons.ttf")), &font).expect("the font");
        }
        let ssh = at("ssh");
        // No program is started while this one is open for writing.
        started::spawn_alone(|| {
            let mut out = File::create(&ssh).expect("the stand-in");
            out.write_all(include_bytes!("../../../ssh/tests/common/fake-ssh.sh"))
                .expect("written");
            out.set_permissions(fs::Permissions::from_mode(0o755))
                .expect("runnable");
        });
        let env = [
            ("HOME", dir.display().to_string()),
            ("PATH", std::env::var("PATH").unwrap_or_default()),
            ("KSPROXY_CONFIG_DIR", at("c")),
            ("KSPROXY_STATE_DIR", at("s")),
            // No keychain of this machine: a Mac has `security` under any HOME.
            ("KSPROXY_SECURITY", "/nonexistent/security".to_owned()),
            ("KSPROXY_SSH", ssh),
            ("TERM", "xterm".to_owned()),
            ("TZ", "UTC".to_owned()),
        ];
        let env = env.into_iter().map(|(name, value)| (name.to_owned(), value)).collect();
        World { dir, env, words: &[] }
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).ok();
    }
}

pub struct Written {
    pub bytes: Vec<u8>,
    pub last: Instant,
}

// One version on a terminal of its own, which is its controlling terminal.
pub struct Session {
    pub child: Child,
    pub own: Option<File>,
    // The side of the program, held to read the settings of the terminal after its end.
    pub side: OwnedFd,
    pub written: Arc<Mutex<Written>>,
    pub vt: Vt,
    pub played: usize,
}

pub fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn size(columns: usize, rows: usize) -> libc::winsize {
    libc::winsize {
        ws_row: rows as u16,
        ws_col: columns as u16,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

// What of the settings of a terminal raw mode changes. None on a Mac once the program that had the terminal is gone:
// macOS takes the terminal back from whoever holds it then, so there these settings are compared with nothing. Linux
// compares them.
pub fn modes(side: &OwnedFd) -> Option<(bool, bool, bool, bool)> {
    // SAFETY: a struct of zeros is a value of termios, which tcgetattr fills.
    let mut now: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: tcgetattr writes into the struct that the pointer names.
    let read = unsafe { libc::tcgetattr(side.as_raw_fd(), &raw mut now) };
    if cfg!(target_os = "macos") && read != 0 {
        return None;
    }
    assert_eq!(read, 0, "{}", std::io::Error::last_os_error());
    let local = |flag| now.c_lflag & flag != 0;
    Some((
        local(libc::ECHO),
        local(libc::ICANON),
        local(libc::ISIG),
        now.c_iflag & libc::ICRNL != 0,
    ))
}

impl Session {
    pub fn start(version: Version, world: &World, flag: &str) -> Session {
        let (mut own, mut other) = (0, 0);
        let first = size(100, 24);
        let null = std::ptr::null_mut::<libc::termios>();
        // SAFETY: openpty writes the two descriptors, reads the size, and takes null for a name and modes.
        let failed = unsafe {
            libc::openpty(
                &raw mut own,
                &raw mut other,
                std::ptr::null_mut(),
                null.cast(),
                (&raw const first).cast_mut(),
            )
        };
        assert_eq!(failed, 0, "no terminal");
        // SAFETY: both descriptors are new, and each is owned here once.
        let (own, side) = unsafe { (File::from_raw_fd(own), OwnedFd::from_raw_fd(other)) };
        // SAFETY: only sets the flag, so that no program holds the side of the test.
        unsafe { libc::fcntl(own.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        let mut env = world.env.clone();
        let mut command = match version {
            Version::Node => {
                let mut command = exec::command(&node().expect("node"), &env);
                command.args([&format!("{ROOT}/bin/ksproxy.js"), "start"]);
                if flag != "--all" {
                    command.arg(flag);
                }
                command.args(["--all", "-i"]);
                command.args(world.words);
                command
            }
            // The program itself where it is named, else this test as the program.
            Version::Rust if std::env::var_os("KSC_PROGRAM").is_some() => {
                let program = std::env::var("KSC_PROGRAM").expect("a path");
                let mut command = exec::command(&program, &env);
                if flag == "--all" {
                    command.args(["start", "--all", "-i"]);
                } else {
                    command.args(["start", flag, "--all", "-i"]);
                }
                command.args(world.words);
                command
            }
            Version::Rust => {
                env.insert(AS_PROGRAM.to_owned(), flag.to_owned());
                let own = std::env::current_exe().expect("this program");
                let mut command = exec::command(own.to_str().expect("UTF-8"), &env);
                command.args([
                    "--exact",
                    "beside::as_the_program",
                    "--nocapture",
                    "--quiet",
                    "--test-threads=1",
                ]);
                command
            }
        };
        let stream = || Stdio::from(side.try_clone().expect("a descriptor"));
        command.stdin(stream()).stdout(stream()).stderr(stream());
        // SAFETY: setsid and ioctl are both allowed between fork and exec; 0 is the terminal by then.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = started::spawn_alone(|| command.spawn()).expect("the program runs");
        let written = Arc::new(Mutex::new(Written {
            bytes: Vec::new(),
            last: Instant::now(),
        }));
        let (into, mut from) = (written.clone(), own.try_clone().expect("a descriptor"));
        std::thread::spawn(move || {
            let mut piece = [0; 4096];
            loop {
                // With a wait that ends, so that this reader lets go of the terminal once the test does.
                let mut asked = libc::pollfd {
                    fd: from.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                // SAFETY: poll reads and writes the one entry.
                let ready = unsafe { libc::poll(&raw mut asked, 1, 50) };
                if Arc::strong_count(&into) == 1 {
                    return;
                }
                if ready == 0 {
                    continue;
                }
                match from.read(&mut piece) {
                    Ok(read @ 1..) => {
                        let mut all = lock(&into);
                        all.bytes.extend_from_slice(&piece[..read]);
                        all.last = Instant::now();
                    }
                    _ => return,
                }
            }
        });
        Session {
            child,
            own: Some(own),
            side,
            written,
            vt: Vt::new(100, 24),
            played: 0,
        }
    }

    // Plays what came since the last look.
    pub fn look(&mut self) {
        let written = lock(&self.written);
        let new = &written.bytes[self.played..];
        // A sign or a code that is not whole yet waits for the next look.
        let mut end = new.len();
        while std::str::from_utf8(&new[..end]).is_err() {
            end -= 1;
        }
        if let Some(escape) = new[..end].iter().rposition(|byte| *byte == 0x1b) {
            let whole = new[escape..end].iter().skip(2).any(|byte| (b'@'..=b'~').contains(byte));
            if !whole {
                end = escape;
            }
        }
        self.vt.play(std::str::from_utf8(&new[..end]).expect("text"));
        self.played += end;
    }

    // Waits until the screen holds the text and then writes nothing for a while.
    pub fn until(&mut self, text: &str) {
        let started = Instant::now();
        loop {
            self.look();
            let screen = self.vt.screen().join("\n");
            let plain: String = strip_looks(&screen);
            let quiet = lock(&self.written).last.elapsed() >= QUIET;
            if quiet && plain.contains(text) {
                return;
            }
            assert!(started.elapsed() < DEADLINE, "waited for {text:?} on:\n{screen}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn press(&mut self, keys: &str) {
        let own = self.own.as_mut().expect("an open terminal");
        own.write_all(keys.as_bytes()).expect("a key");
        lock(&self.written).last = Instant::now();
    }

    pub fn resize(&mut self, columns: usize, rows: usize) {
        self.look();
        self.vt.resize(columns, rows);
        let new = size(columns, rows);
        let own = self.own.as_ref().expect("an open terminal");
        // SAFETY: TIOCSWINSZ reads the struct that the pointer names; the kernel sends SIGWINCH.
        assert_eq!(
            unsafe { libc::ioctl(own.as_raw_fd(), libc::TIOCSWINSZ, &raw const new) },
            0
        );
    }

    pub fn signal(&self, signal: i32) {
        let pid = i32::try_from(self.child.id()).expect("a pid");
        // SAFETY: the pid is of a child that has not been waited for.
        unsafe { libc::kill(pid, signal) };
    }

    pub fn end(&mut self) -> i32 {
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().expect("the program") {
                // What it wrote last may still be on the way.
                while lock(&self.written).last.elapsed() < Duration::from_millis(300) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                if self.own.is_some() {
                    self.look();
                }
                return status.code().unwrap_or(-1);
            }
            assert!(started.elapsed() < DEADLINE, "no end:\n{}", self.vt.screen().join("\n"));
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            self.signal(libc::SIGTERM);
            let started = Instant::now();
            while matches!(self.child.try_wait(), Ok(None)) && started.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(20));
            }
            self.child.kill().ok();
            self.child.wait().ok();
        }
        // A terminal is emptied before it is closed, which a Mac needs.
        // SAFETY: tcflush only takes a descriptor.
        unsafe { libc::tcflush(self.side.as_raw_fd(), libc::TCIOFLUSH) };
    }
}

pub fn strip_looks(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for sign in text.chars() {
        match sign {
            '«' => inside = true,
            '»' => inside = false,
            sign if !inside => out.push(sign),
            _ => {}
        }
    }
    out
}

// Times of day are those of each run: every digit of `HH:MM:SS` becomes a t.
pub fn masked(line: &str) -> String {
    if let Some((before, _)) = line.split_once("http://127.0.0.1:") {
        return format!("{before}http://127.0.0.1:PORT/#k=KEY");
    }
    // The rest of a key that the width of the terminal put on a row of its own.
    if line.len() >= 4 && line.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return "KEY".to_owned();
    }
    let mut signs: Vec<char> = line.chars().collect();
    for at in 0..signs.len().saturating_sub(7) {
        let shape = signs[at..at + 8].iter().enumerate().all(|(i, sign)| {
            if i == 2 || i == 5 {
                *sign == ':'
            } else {
                sign.is_ascii_digit()
            }
        });
        if shape {
            signs[at..at + 8].copy_from_slice(&['t', 't', ':', 't', 't', ':', 't', 't']);
        }
    }
    let line: String = signs.into_iter().collect();
    // So are process ids.
    match line.split_once(", pid ") {
        Some((before, _)) => format!("{before}, pid N"),
        None => line,
    }
}
