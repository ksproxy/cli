//! `start -i` beside Node 0.28.0: each version on a real terminal of its own, with the same keys, and what both show is
//! compared cell by cell. `ksproxy` in Rust has no command line yet, so a process of this test does what `commands` does
//! for `start -i`. Without Node 24 on the machine, or without src/, nothing is compared.

// openpty, the settings and the size of a terminal, and the controlling terminal of a child are libc's.
#![allow(unsafe_code)]

#[path = "beside/vt.rs"]
mod vt;

use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ksp_base::{Env, exec, js, started};
use ksp_screen::{Screen, ScreenOptions};
use ksp_start::input::Input;
use ksp_start::io::Io;
use ksp_start::many::{Plan, start_many};
use ksp_start::screen_host::ScreenHost;
use ksp_start::signals::ProcessSignals;
use ksp_start::start::{Host, StartOptions, start};
use serde_json::{Value, json};
use vt::Vt;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
// Generous: only so that a fault fails the test instead of hanging it.
const DEADLINE: Duration = Duration::from_secs(90);
// A screen that writes nothing for this long is taken as done.
const QUIET: Duration = Duration::from_millis(700);
// Says to a process of this test that it is the program.
const AS_PROGRAM: &str = "KSC_BESIDE_AS_PROGRAM";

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
enum Version {
    Node,
    Rust,
}

fn node() -> Option<String> {
    let named = std::env::var("KSC_NODE").ok();
    let found = named
        .into_iter()
        .chain(["/opt/node24/bin/node".to_owned(), "node".to_owned()])
        .find(|node| {
            let env: Env = std::env::vars().collect();
            let version = exec::command(node, &env).arg("--version").output();
            version.is_ok_and(|output| output.stdout.starts_with(b"v24.") || output.stdout.starts_with(b"v26."))
        });
    found.filter(|_| fs::metadata(format!("{ROOT}/src/cli.js")).is_ok())
}

// The folders of one run. Both versions get the same path, one after the other.
struct World {
    dir: PathBuf,
    env: Env,
}

impl World {
    fn new(name: &str, inventory: &Value, shop: bool) -> World {
        let dir = PathBuf::from(format!("/tmp/kscb-{}-{name}", std::process::id()));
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
        let ssh = at("ssh");
        // No program is started while this one is open for writing.
        started::spawn_alone(|| {
            let mut out = File::create(&ssh).expect("the stand-in");
            out.write_all(include_bytes!("../../ssh/tests/common/fake-ssh.sh"))
                .expect("written");
            out.set_permissions(fs::Permissions::from_mode(0o755))
                .expect("runnable");
        });
        let env = [
            ("HOME", dir.display().to_string()),
            ("PATH", std::env::var("PATH").unwrap_or_default()),
            ("KSPROXY_CONFIG_DIR", at("c")),
            ("KSPROXY_STATE_DIR", at("s")),
            ("KSPROXY_SSH", ssh),
            ("TERM", "xterm".to_owned()),
            ("TZ", "UTC".to_owned()),
        ];
        let env = env.into_iter().map(|(name, value)| (name.to_owned(), value)).collect();
        World { dir, env }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).ok();
    }
}

struct Written {
    bytes: Vec<u8>,
    last: Instant,
}

// One version on a terminal of its own, which is its controlling terminal.
struct Session {
    child: Child,
    own: Option<File>,
    // The side of the program, held to read the settings of the terminal after its end.
    side: OwnedFd,
    written: Arc<Mutex<Written>>,
    vt: Vt,
    played: usize,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn size(columns: usize, rows: usize) -> libc::winsize {
    libc::winsize {
        ws_row: rows as u16,
        ws_col: columns as u16,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

// What of the settings of a terminal raw mode changes.
fn modes(side: &OwnedFd) -> (bool, bool, bool, bool) {
    // SAFETY: a struct of zeros is a value of termios, which tcgetattr fills.
    let mut now: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: tcgetattr writes into the struct that the pointer names.
    assert_eq!(unsafe { libc::tcgetattr(side.as_raw_fd(), &raw mut now) }, 0);
    let local = |flag| now.c_lflag & flag != 0;
    (
        local(libc::ECHO),
        local(libc::ICANON),
        local(libc::ISIG),
        now.c_iflag & libc::ICRNL != 0,
    )
}

impl Session {
    fn start(version: Version, world: &World, flag: &str) -> Session {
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
                let node = node().expect("node");
                let mut command = exec::command(&node, &env);
                command.args([&format!("{ROOT}/bin/ksproxy.js"), "start", flag, "--all", "-i"]);
                if flag == "--all" {
                    command = exec::command(&node, &env);
                    command.args([&format!("{ROOT}/bin/ksproxy.js"), "start", "--all", "-i"]);
                }
                command
            }
            Version::Rust => {
                env.insert(AS_PROGRAM.to_owned(), flag.to_owned());
                let own = std::env::current_exe().expect("this program");
                let mut command = exec::command(own.to_str().expect("UTF-8"), &env);
                command.args([
                    "--exact",
                    "as_the_program",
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
    fn look(&mut self) {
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
    fn until(&mut self, text: &str) {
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

    fn press(&mut self, keys: &str) {
        let own = self.own.as_mut().expect("an open terminal");
        own.write_all(keys.as_bytes()).expect("a key");
        lock(&self.written).last = Instant::now();
    }

    fn resize(&mut self, columns: usize, rows: usize) {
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

    fn signal(&self, signal: i32) {
        let pid = i32::try_from(self.child.id()).expect("a pid");
        // SAFETY: the pid is of a child that has not been waited for.
        unsafe { libc::kill(pid, signal) };
    }

    fn end(&mut self) -> i32 {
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

fn strip_looks(text: &str) -> String {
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
fn masked(line: &str) -> String {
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

#[derive(Debug, PartialEq)]
enum Seen {
    Picture(Vec<String>),
    Modes(bool, bool, bool, bool, bool),
    Settings((bool, bool, bool, bool)),
    Exit(i32),
    Events(Vec<String>),
}

// What one version showed, in order.
struct Run<'w> {
    world: &'w World,
    session: Session,
    seen: Vec<(String, Seen)>,
}

impl Run<'_> {
    fn until(&mut self, text: &str) {
        self.session.until(text);
    }

    fn press(&mut self, keys: &str, text: &str) {
        self.session.press(keys);
        self.session.until(text);
    }

    // The screen as it is now.
    fn picture(&mut self, name: &str) {
        let screen = self.session.vt.screen().iter().map(|line| masked(line)).collect();
        self.seen.push((name.to_owned(), Seen::Picture(screen)));
    }

    // The rows of the table of the last picture, in the order of their text: with several projects the order in which
    // `start` hands the targets to the screen is that of its starts.
    fn sorted(&mut self) {
        if let Some((_, Seen::Picture(rows))) = self.seen.last_mut()
            && let Some(table) = rows.get_mut(2..5)
        {
            table.sort();
        }
    }

    // All lines of the end, in the order of their text.
    fn sorted_end(&mut self) {
        let end = self.seen.iter_mut().find(|(what, _)| what == "the end");
        if let Some((_, Seen::Picture(lines))) = end {
            lines.sort();
        }
    }

    // A line that a call writes to the log while start runs.
    fn call(&self, entry: &Value) {
        self.call_of("", entry);
    }

    fn call_of(&self, project: &str, entry: &Value) {
        let mut log = fs::OpenOptions::new()
            .append(true)
            .open(self.world.file(&format!("s/{project}logs/audit.log")))
            .expect("the log");
        writeln!(log, "{}", js::stringify(entry)).expect("the entry");
    }

    fn events(&self) -> Vec<String> {
        let text = fs::read_to_string(self.world.file("s/logs/audit.log")).unwrap_or_default();
        text.lines()
            .filter_map(|line| js::parse(line).ok())
            .map(|entry| {
                let text = |key: &str| entry[key].as_str().unwrap_or_default().to_owned();
                format!("{} {} {}", text("event"), text("target"), text("reason"))
            })
            .collect()
    }

    // The end: what the terminal shows then, and its modes.
    fn ended(&mut self) {
        let code = self.session.end();
        let vt = &self.session.vt;
        let normal = vt.normal_text().iter().map(|line| masked(line)).collect();
        let shown = Seen::Modes(vt.alternate, vt.cursor_shown, vt.wrap, vt.paste, vt.unknown.is_empty());
        self.seen.push(("the end".to_owned(), Seen::Picture(normal)));
        self.seen.push(("the modes at the end".to_owned(), shown));
        self.seen.push((
            "the settings at the end".to_owned(),
            Seen::Settings(modes(&self.session.side)),
        ));
        self.seen.push(("the exit code".to_owned(), Seen::Exit(code)));
    }
}

// Runs the same steps with each version and compares what they showed.
fn beside(name: &str, inventory: &Value, shop: bool, steps: impl Fn(&mut Run)) {
    if node().is_none() {
        eprintln!("{name}: no Node 24 here, or no src/: nothing to compare with");
        return;
    }
    let flag = if shop { "--all-projects" } else { "--all" };
    let seen = |version| {
        let world = World::new(name, inventory, shop);
        let session = Session::start(version, &world, flag);
        let mut run = Run {
            world: &world,
            session,
            seen: Vec::new(),
        };
        steps(&mut run);
        std::mem::take(&mut run.seen)
    };
    let node = seen(Version::Node);
    let rust = seen(Version::Rust);
    for ((what, node), (_, rust)) in node.iter().zip(&rust) {
        match (node, rust) {
            (Seen::Picture(node), Seen::Picture(rust)) => {
                assert_eq!(rust.join("\n"), node.join("\n"), "{name}: {what}");
            }
            _ => assert_eq!(rust, node, "{name}: {what}"),
        }
    }
    assert_eq!(node.len(), rust.len(), "{name}");
}

fn two_servers() -> Value {
    json!({ "targets": { "ssh": [
        { "name": "web1", "host": "web1.example.com", "allow": ["uptime"], "description": "the front" },
        { "name": "web2", "host": "web2.example.com", "allow": ["uptime", "df -h"], "block": ["rm *"] }
    ] } })
}

fn call(call_id: &str, more: Value) -> Value {
    let mut entry = json!({"ts": "2026-01-02T03:04:05.000Z", "kind": "ssh", "target": "web1",
        "decision": "allowed", "callId": call_id, "command": "uptime"});
    let into = entry.as_object_mut().expect("an object");
    into.extend(more.as_object().expect("an object").clone());
    entry
}

fn done(call_id: &str) -> Value {
    call(
        call_id,
        json!({"exitCode": 0, "durationMs": 400, "stdoutBytes": 10, "stderrBytes": 0}),
    )
}

const C1: &str = "1111111111111111";
const C2: &str = "2222222222222222";

#[test]
fn a_reconnect_with_r() {
    beside("reconnect", &two_servers(), false, |run| {
        run.until("2 targets: 2 up");
        run.picture("the open screen");
        run.press("\tr", "web1 is up: reconnect? y/n");
        run.picture("the question");
        run.press("y", "2 targets: 2 up");
        run.until("REOPEN");
        run.picture("after the reconnect");
        run.press("\u{3}", "CLOSING");
        run.ended();
    });
}

#[test]
fn a_password_question_over_the_screen() {
    let inventory = json!({ "targets": {
        "ssh": [{ "name": "web1", "host": "web1.example.com", "allow": ["uptime"] }],
        "http": [{ "name": "api", "baseUrl": "http://127.0.0.1:1/", "allow": ["GET /x"],
            "credentials": { "token": { "from": "secret", "key": "API_TOKEN" } } }]
    } });
    beside("secret", &inventory, false, |run| {
        run.until("API_TOKEN for api (hidden, Enter to skip):");
        run.press("\r", "1 skipped");
        run.press("\t\u{1b}[B", "s secret");
        run.picture("the skipped target");
        run.press("s", "API_TOKEN (typed hidden):");
        run.picture("the question of the secret");
        run.press("t0ken-value\r", "passphrase");
        run.picture("the question of the passphrase");
        run.press("one long passphrase\r", "passphrase");
        run.picture("the passphrase again");
        run.press("one long passphrase\r", "2 targets: 2 up");
        run.picture("after the secret");
        run.press("q", "stop ksproxy and close every target? y/n");
        run.picture("the question to stop");
        run.press("y", "CLOSING");
        run.ended();
    });
}

#[test]
fn a_box_open_at_the_end() {
    beside("box", &two_servers(), false, |run| {
        run.until("2 targets: 2 up");
        run.press("\tv", "allow:");
        run.picture("the box of a target");
        run.session.signal(libc::SIGTERM);
        run.until("CLOSING");
        run.ended();
    });
}

#[test]
fn a_stop_at_each_view() {
    let views: [(&str, &str, &str); 8] = [
        ("log", "", "following"),
        ("table", "\t", "t hide table"),
        ("search", "/web", " / web"),
        ("id", "g11", " id: 11"),
        ("row", "v", "status:"),
        ("confirm", "q", "y/n"),
        ("page", "c", "back to the screen"),
        ("hidden", "t", "following"),
    ];
    for (name, keys, shows) in views {
        for how in ["ctrl-c", "sigint", "sighup"] {
            // A stop by each way at each view would take long: each view takes two ways.
            if (how == "sighup") == (name.len() % 2 == 0) {
                continue;
            }
            beside(&format!("{name}-{how}"), &two_servers(), false, |run| {
                run.until("2 targets: 2 up");
                run.call(&done(C1));
                run.until("uptime");
                run.press(keys, shows);
                run.picture("the view");
                match how {
                    "ctrl-c" => run.session.press("\u{3}"),
                    "sigint" => run.session.signal(libc::SIGINT),
                    _ => run.session.signal(libc::SIGHUP),
                }
                run.until("CLOSING");
                run.ended();
            });
        }
    }
}

#[test]
fn a_resize_while_calls_run() {
    beside("resize", &two_servers(), false, |run| {
        run.until("2 targets: 2 up");
        run.call(&call(C1, json!({"event": "call_start"})));
        run.until("STARTED");
        run.picture("a call that runs");
        run.session.resize(60, 14);
        // Each size is waited for by what only its own drawing has: the old one, cut by the terminal, lacks it.
        run.until("switc…");
        run.picture("small");
        run.call(&call(
            C2,
            json!({"event": "call_start", "command": "df -h", "target": "web2"}),
        ));
        run.until("22222222");
        run.call(&done(C1));
        run.until("0.4s");
        run.picture("one call ended");
        run.session.resize(130, 30);
        run.until("t hide table  q quit");
        run.picture("wide");
        run.session.resize(20, 8);
        // The ellipsis is of the new drawing: the old one, cut by the terminal itself, has none.
        run.until("default  …");
        run.picture("narrow");
        run.session.resize(100, 24);
        run.until("following");
        run.press("\u{3}", "CLOSING");
        run.ended();
    });
}

#[test]
fn two_projects() {
    beside("projects", &two_servers(), true, |run| {
        run.until("3 targets: 3 up");
        // The rows of the table are compared as a set: see `sorted`.
        run.picture("both projects");
        run.sorted();
        let entry = json!({"ts": "2026-01-02T03:04:05.000Z", "kind": "ssh", "target": "shop1", "decision": "allowed",
            "callId": C1, "command": "ls", "exitCode": 0, "durationMs": 7});
        run.call_of("p/shop/", &entry);
        run.until("shop/shop1");
        run.picture("a call of the project");
        run.sorted();
        run.press("v", "status:");
        run.picture("the box of a call of the project");
        run.sorted();
        run.press("vc", "back to the screen");
        run.press("\r", "3 targets");
        run.press("qy", "CLOSING");
        run.ended();
        // The starts of the projects print as each gets on, which differs from run to run.
        run.sorted_end();
    });
}

#[test]
fn the_page_of_c() {
    beside("page", &two_servers(), false, |run| {
        run.until("2 targets: 2 up");
        run.press("c", "back to the screen");
        run.picture("the page");
        run.call(&done(C1));
        run.press("x", "back to the screen");
        run.picture("the page while a row came");
        run.press("\u{1b}", "uptime");
        run.picture("back");
        run.press("c", "back to the screen");
        run.press("\u{3}", "CLOSING");
        run.ended();
    });
}

#[test]
fn the_box_of_a_call_with_its_rule() {
    beside("rule", &two_servers(), false, |run| {
        run.until("2 targets: 2 up");
        let history = fs::read_to_string(run.world.file("s/logs/rules.jsonl")).expect("the history of the rules");
        let version = history
            .lines()
            .filter_map(|line| js::parse(line).ok())
            .find(|record| record["name"] == "web2")
            .map(|record| record["rulesVersion"].clone())
            .expect("a version of web2");
        let refused = call(
            C2,
            json!({"target": "web2", "command": "rm -rf /srv", "decision": "refused",
            "reason": "blocked by rule rm *", "ruleAt": "block[0]", "rulesVersion": version}),
        );
        let allowed = call(
            C1,
            json!({"target": "web2", "command": "df -h", "exitCode": 0, "durationMs": 5,
            "ruleAt": "allow[1]", "rulesVersion": version, "review": {"reason": "looks fine"}}),
        );
        run.call(&allowed);
        run.call(&refused);
        run.until("DENIED");
        run.picture("the rows");
        run.press("v", "status: DENIED");
        run.picture("the box of the refused call");
        run.press("v\u{1b}[Av", "status: ok");
        run.picture("the box of the allowed call");
        run.press("v\u{3}", "CLOSING");
        run.ended();
    });
}

#[test]
fn a_terminal_that_is_closed() {
    beside("closed", &two_servers(), false, |run| {
        run.until("2 targets: 2 up");
        run.press("\tv", "allow:");
        // The test side of the terminal goes: the kernel sends SIGHUP and the input ends.
        lock(&run.session.written).last = Instant::now();
        drop(run.session.own.take());
        run.session.written = Arc::new(Mutex::new(Written {
            bytes: Vec::new(),
            last: Instant::now(),
        }));
        let code = run.session.end();
        run.seen.push(("the exit code".to_owned(), Seen::Exit(code)));
        let events = run.events();
        run.seen.push(("the log".to_owned(), Seen::Events(events)));
    });
}
