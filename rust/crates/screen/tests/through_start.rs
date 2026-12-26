//! The screen with a real `start` of this process: its rows, its input on a terminal of the test, its signals, and the
//! stand-in ssh of the part ssh.

// openpty and the settings of a terminal are libc's.
#![allow(unsafe_code)]

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

#[cfg(target_os = "linux")]
#[path = "../../start/tests/support/auth.rs"]
mod auth;
#[cfg(target_os = "linux")]
#[path = "../../mcpkind/tests/common/http.rs"]
mod http;
#[cfg(target_os = "linux")]
#[path = "../../mcpkind/tests/common/mcp.rs"]
mod mcp;

use std::fs::{self, File};
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ksp_base::traits::{Kinds, Typed};
use ksp_base::{Env, js, started};
use ksp_screen::{Screen, ScreenOptions};
use ksp_start::input::Input;
use ksp_start::io::{Io, Stream};
use ksp_start::screen_host::ScreenHost;
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::start::{Host, StartOptions, start};
use serde_json::{Value, json};

const LEAVE: &str = "\u{1b}[?1049l";
// Generous: only so that a fault fails the test instead of hanging it.
const DEADLINE: Duration = Duration::from_secs(60);

// A stream that keeps what is written, as a terminal of 120 by 24.
#[derive(Default)]
struct Kept(Mutex<String>, Stall, Fault);

// What the next writes and the size are, for a screen that fails.
#[derive(Default)]
struct Fault {
    // `FAILS` or `PANICS` (once), else 0.
    next: AtomicUsize,
    // Columns in place of 120, so that a resize draws again.
    columns: AtomicUsize,
}

const FAILS: usize = 1;
const PANICS: usize = 2;

// While set, a write waits, as to a terminal that nobody reads.
#[derive(Default)]
struct Stall {
    set: Mutex<bool>,
    ended: Condvar,
}

impl Kept {
    fn text(&self) -> String {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn stall(&self, on: bool) {
        *self.1.set.lock().unwrap_or_else(PoisonError::into_inner) = on;
        self.1.ended.notify_all();
    }
}

impl Stream for Kept {
    fn write(&self, text: &str) -> std::io::Result<()> {
        match self.2.next.load(Ordering::SeqCst) {
            FAILS => return Err(std::io::Error::other("the terminal takes nothing")),
            PANICS => {
                self.2.next.store(0, Ordering::SeqCst);
                panic!("a fault of the drawing");
            }
            _ => {}
        }
        let mut stalled = self.1.set.lock().unwrap_or_else(PoisonError::into_inner);
        while *stalled {
            stalled = self.1.ended.wait(stalled).unwrap_or_else(PoisonError::into_inner);
        }
        drop(stalled);
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push_str(text);
        Ok(())
    }
    fn is_tty(&self) -> bool {
        true
    }
    fn columns(&self) -> Option<u64> {
        match self.2.columns.load(Ordering::SeqCst) {
            0 => Some(120),
            columns => u64::try_from(columns).ok(),
        }
    }
    fn rows(&self) -> Option<u64> {
        Some(24)
    }
    fn device(&self) -> Option<u64> {
        Some(1)
    }
}

// The terminal of the input: the side that the test types into, and the side that the program reads.
struct Terminal {
    typing: File,
    side: OwnedFd,
}

impl Terminal {
    fn new() -> Terminal {
        let (mut own, mut other) = (0, 0);
        let null = std::ptr::null_mut();
        // SAFETY: openpty writes the two descriptors, and takes null for a name, modes and a size.
        let failed = unsafe { libc::openpty(&raw mut own, &raw mut other, null, null.cast(), null.cast()) };
        assert_eq!(failed, 0, "a terminal");
        // SAFETY: both are new descriptors that nothing else owns.
        let (typing, side) = unsafe { (File::from_raw_fd(own), OwnedFd::from_raw_fd(other)) };
        Terminal { typing, side }
    }

    // Whether lines are not waited for: raw mode.
    fn raw(&self) -> bool {
        // SAFETY: a struct of zeros is a value of termios, which tcgetattr fills.
        let mut now: libc::termios = unsafe { std::mem::zeroed() };
        // SAFETY: tcgetattr writes into the struct that the pointer names.
        assert_eq!(unsafe { libc::tcgetattr(self.side.as_raw_fd(), &raw mut now) }, 0);
        now.c_lflag & libc::ICANON == 0
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // A terminal is emptied before it is closed, which a Mac needs.
        // SAFETY: tcflush only takes a descriptor.
        unsafe { libc::tcflush(self.side.as_raw_fd(), libc::TCIOFLUSH) };
    }
}

// The folders of one test, removed at its end. Short, so that the paths of the sockets fit.
struct World {
    dir: PathBuf,
    env: Env,
}

static NEXT: AtomicUsize = AtomicUsize::new(0);

// One run at a time: raw mode is of the one terminal of a process.
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

impl World {
    fn new(inventory: &Value) -> World {
        let next = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = PathBuf::from(format!("/tmp/ksc-{}-{next}", tmp_names::tag()));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(dir.join("c")).expect("the folders");
        let dir = dir.canonicalize().expect("its real path");
        let at = |name: &str| format!("{}/{name}", dir.display());
        fs::write(at("c/inventory.json"), js::stringify(inventory)).expect("the inventory");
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
            // No keychain of this machine: a Mac has `security` under any HOME.
            ("KSPROXY_SECURITY", "/nonexistent/security".to_owned()),
            ("KSPROXY_SSH", ssh),
            ("KSPROXY_FAKE_LOG", at("ssh.log")),
            // So that the texts of the screen are whole.
            ("NO_COLOR", "1".to_owned()),
        ];
        let env = env.into_iter().map(|(name, value)| (name.to_owned(), value)).collect();
        World { dir, env }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).ok();
    }
}

// A `start --all --interactive` that runs, as the command line makes it.
struct Running {
    terminal: Terminal,
    // Held as the command line holds it.
    _screen: Arc<Screen>,
    signals: ProcessSignals,
    out: Arc<Kept>,
    err: Arc<Kept>,
    done: tokio::task::JoinHandle<Result<i32, String>>,
}

fn run(world: &World) -> Running {
    run_with(world, ksp_kinds::all(), |_| {})
}

fn run_with(world: &World, kinds: Kinds, adjust: impl FnOnce(&mut Host)) -> Running {
    let terminal = Terminal::new();
    let (out, err) = (Arc::new(Kept::default()), Arc::new(Kept::default()));
    let io = Io {
        stdout: out.clone(),
        stderr: err.clone(),
    };
    let input = Input::from_fd(terminal.side.as_raw_fd());
    let signals = ProcessSignals::listen().expect("listen");
    let kinds = Arc::new(kinds);
    let screen = Arc::new(Screen::new(ScreenOptions {
        io: io.clone(),
        env: world.env.clone(),
        input: input.clone(),
        signals: signals.clone(),
        label: "default".to_owned(),
        several: false,
        serves: "--all".to_owned(),
        verbose: false,
        kinds: kinds.clone(),
    }));
    let mut host = Host::new(kinds, io, input, signals.clone());
    host.rows = Some(screen.rows());
    host.terminal = Some(screen.terminal());
    let as_host: Arc<dyn ScreenHost> = screen.clone();
    host.screen = Some(as_host);
    adjust(&mut host);
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let done = tokio::spawn(start(options, world.env.clone(), host));
    Running {
        terminal,
        _screen: screen,
        signals,
        out,
        err,
        done,
    }
}

impl Running {
    // Waits until the screen has written this.
    async fn shows(&self, text: &str) {
        let started = Instant::now();
        while !self.err.text().contains(text) {
            assert!(
                !self.done.is_finished() && started.elapsed() < DEADLINE,
                "waited for {text:?}\nstdout: {}\nstderr: {:?}",
                self.out.text(),
                self.err.text()
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    // What the screen writes after these keys holds the text.
    async fn press(&mut self, keys: &str, text: &str) {
        let before = self.err.text().len();
        self.terminal.typing.write_all(keys.as_bytes()).expect("typed");
        let started = Instant::now();
        while !self.err.text()[before..].contains(text) {
            assert!(
                !self.done.is_finished() && started.elapsed() < DEADLINE,
                "after {keys:?}: waited for {text:?}\nstderr: {:?}",
                &self.err.text()[before..]
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    // The end of the run: the screen gave the terminal back, and start closed after it.
    async fn ended(self) -> String {
        let code = tokio::time::timeout(DEADLINE, self.done)
            .await
            .expect("it ends")
            .expect("no panic");
        assert_eq!(code, Ok(0), "{:?}", self.err.text());
        assert!(!self.terminal.raw(), "raw mode is off");
        let err = self.err.text();
        let (_, after) = err.rsplit_once(LEAVE).expect("the full screen was left");
        let closing = format!("{}{after}", self.out.text());
        assert!(closing.contains("CLOSING"), "{closing:?}");
        err
    }
}

fn two_servers() -> Value {
    json!({ "targets": { "ssh": [
        { "name": "web1", "host": "web1.example.com", "allow": ["uptime"], "description": "the front" },
        { "name": "web2", "host": "web2.example.com", "allow": ["uptime", "df -h"] }
    ] } })
}

#[tokio::test(flavor = "multi_thread")]
async fn the_screen_opens_when_start_is_ready_and_r_reconnects() {
    let _one = ONE.lock().await;
    let world = World::new(&two_servers());
    let mut running = run(&world);
    running.shows("2 targets: 2 up").await;
    running.shows(" following").await;
    assert!(running.terminal.raw());
    // What start said before the screen opened is on the normal screen.
    assert!(running.out.text().contains("Ctrl-C closes every connection."));
    running.press("\tr", "web1 is up: reconnect? y/n").await;
    // The rows of the reconnect come through the log.
    running.press("y", "REOPEN").await;
    let opened = || {
        let log = fs::read_to_string(world.dir.join("ssh.log")).unwrap_or_default();
        log.lines()
            .filter(|line| line.contains("web1.example.com") && format!("|{line}").contains("|-M|"))
            .count()
    };
    let started = Instant::now();
    while opened() < 2 {
        assert!(started.elapsed() < DEADLINE, "no second connection");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    running.press("v", "allow:").await;
    running.press("\u{3}", LEAVE).await;
    running.ended().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn s_saves_a_missing_secret_with_the_questions_over_the_screen() {
    let _one = ONE.lock().await;
    let world = World::new(&json!({ "targets": {
        "ssh": [{ "name": "web1", "host": "web1.example.com", "allow": ["uptime"] }],
        "http": [{ "name": "api", "baseUrl": "http://127.0.0.1:1/", "allow": ["GET /x"],
            "credentials": { "token": { "from": "secret", "key": "API_TOKEN" } } }]
    } }));
    let mut running = run(&world);
    // start asks for it first, on the normal screen: skipped here.
    running.shows("API_TOKEN for api (hidden, Enter to skip): ").await;
    running.press("\r", "1 skipped").await;
    running.shows(" following").await;
    // The table, the second target, and the key of a missing secret.
    running.press("\t\u{1b}[B?", "type the missing secret").await;
    running.press("s", "API_TOKEN (typed hidden): ").await;
    // The store is new: it asks for its passphrase twice, on the bottom line too.
    running.press("t0ken-value\r", "passphrase").await;
    running.press("one long passphrase\r", "passphrase").await;
    running.press("one long passphrase\r", "remembered API_TOKEN").await;
    running.shows("2 targets: 2 up").await;
    let screen = running.err.text();
    assert!(!screen.contains("t0ken-value") && !screen.contains("one long passphrase"));
    running.press("q", "stop ksproxy and close every target? y/n").await;
    running.press("y", LEAVE).await;
    let err = running.ended().await;
    assert!(!err.contains("t0ken-value"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_end_while_a_box_is_open_gives_the_terminal_back() {
    let _one = ONE.lock().await;
    let world = World::new(&two_servers());
    let mut running = run(&world);
    running.shows("2 targets: 2 up").await;
    running.shows(" following").await;
    running.press("\tv", "allow:").await;
    running.signals.send(Signal::Terminate);
    let err = running.ended().await;
    assert!(err.ends_with(LEAVE) || err.contains(LEAVE));
}

// Lifts the stall when it is dropped: also when the test fails, so that it does not hang.
struct Stalled(Arc<Kept>);

impl Drop for Stalled {
    fn drop(&mut self) {
        self.0.stall(false);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_ends_start_when_nobody_reads_the_terminal() {
    let _one = ONE.lock().await;
    let world = World::new(&two_servers());
    let running = run(&world);
    running.shows("2 targets: 2 up").await;
    running.shows(" following").await;
    let _stalled = Stalled(running.err.clone());
    running.err.stall(true);
    // Rows of calls come while the terminal takes nothing: the screen gets stuck in the drawing of them.
    let log = world.dir.join("s/logs/audit.log");
    for id in 0..5 {
        let entry = json!({"ts": "2026-01-02T03:04:05.000Z", "kind": "ssh", "target": "web1", "decision": "allowed",
            "callId": format!("{id:016x}"), "command": "uptime", "event": "call_start"});
        let mut log = fs::OpenOptions::new().append(true).open(&log).expect("the log");
        writeln!(log, "{}", js::stringify(&entry)).expect("the entry");
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    running.signals.send(Signal::Terminate);
    let code = tokio::time::timeout(DEADLINE / 2, running.done).await;
    assert_eq!(code.expect("start ends").expect("no panic"), Ok(0));
    // The session is ended as at any stop.
    let text = fs::read_to_string(&log).expect("the log");
    assert!(text.contains("session_end"), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_screen_closes_and_drops_without_a_start() {
    let _one = ONE.lock().await;
    let terminal = Terminal::new();
    let err = Arc::new(Kept::default());
    let io = Io {
        stdout: Arc::new(Kept::default()),
        stderr: err.clone(),
    };
    let input = Input::from_fd(terminal.side.as_raw_fd());
    let signals = ProcessSignals::listen().expect("listen");
    let screen = Screen::new(ScreenOptions {
        io,
        env: Env::default(),
        input,
        signals,
        label: "default".to_owned(),
        several: false,
        serves: "--all".to_owned(),
        verbose: false,
        kinds: Arc::new(ksp_kinds::all()),
    });
    // A line of a program before the screen shows is one of the normal screen.
    screen.say("a line");
    assert_eq!(err.text(), "ssh: a line\n");
    screen.open().expect("open");
    assert!(terminal.raw());
    drop(screen);
    assert!(!terminal.raw());
}

// A browser login of an mcp target at a reconnect, with the stand-ins of the MCP server and of the authorization
// server. The store is one of a passphrase, which a Mac has not.
#[cfg(target_os = "linux")]
mod login {
    use super::*;

    use std::sync::atomic::AtomicBool;

    use ksp_base::http::{Fetch, FetchError, FetchRequest, Reply};
    use ksp_base::traits::{Boxed, Hook};
    use ksp_mcpkind::kind::McpKind;
    use ksp_wire::control::{Asked, Message, ask_control};

    // While `reachable` is off nothing is reached.
    struct Network {
        reachable: AtomicBool,
        there: http::Loopback,
    }

    impl Fetch for Network {
        fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
            Box::pin(async move {
                if !self.reachable.load(Ordering::SeqCst) {
                    return Err(FetchError {
                        reason: Some("the connection was refused"),
                    });
                }
                self.there.fetch(request).await
            })
        }
    }

    // What a browser asks of an address on this machine: where it is sent on to.
    fn get(address: &str) -> Option<String> {
        use std::io::Read;
        let rest = address.strip_prefix("http://").expect("an address of this machine");
        let (host, path) = rest.split_once('/').expect("a path");
        let mut connection = std::net::TcpStream::connect(host).expect("the server");
        write!(
            connection,
            "GET /{path} HTTP/1.1\r\nHost: {host}\r\nconnection: close\r\n\r\n"
        )
        .expect("asked");
        let mut answer = Vec::new();
        connection.read_to_end(&mut answer).ok();
        String::from_utf8_lossy(&answer).lines().find_map(|line| {
            let (name, value) = line.split_once(": ")?;
            name.eq_ignore_ascii_case("location").then(|| value.to_owned())
        })
    }

    // Plays the user's browser.
    fn browse(address: &str) {
        let address = address.to_owned();
        std::thread::spawn(move || {
            if let Some(back) = get(&address) {
                get(&back);
            }
        });
    }

    // A reconnect whose login writes the store from a spawned task, up to the passphrase question on the bottom line.
    struct AtTheQuestion {
        running: Running,
        world: World,
        sent: Arc<Mutex<Vec<String>>>,
        asked: tokio::task::JoinHandle<Asked>,
        _servers: (auth::AuthServer, mcp::McpHttp),
    }

    async fn at_the_question() -> AtTheQuestion {
        let auth = auth::AuthServer::new(json!({})).await;
        let tools = json!([{"name": "get_issue", "description": "Get one issue",
            "inputSchema": {"type": "object", "properties": {}}}]);
        let server = mcp::McpHttp::new(json!({"tools": tools, "oauth": {"authServer": auth.issuer}})).await;
        let given = auth.giver();
        server.tokens.lock().unwrap_or_else(PoisonError::into_inner).accept =
            Some(Box::new(move |token: &str| given().iter().any(|one| one == token)));
        let world = World::new(&json!({
            "targets": {
                "ssh": [{ "name": "web1", "host": "web1.example.com", "allow": ["uptime"] }],
                "mcp": [{ "name": "cloudflare", "url": server.url, "login": "oauth", "allow": ["get_issue"] }]
            }
        }));
        let network = Arc::new(Network {
            reachable: false.into(),
            there: http::Loopback::default(),
        });
        let mut kinds = ksp_kinds::all();
        kinds.0.retain(|kind| kind.names().key != "mcp");
        kinds.0.push(Arc::new(McpKind::new(network.clone())));
        let opener: Hook = Arc::new(browse);
        let running = run_with(&world, kinds, |host| host.hooks.open_browser = Some(opener));
        running.shows("the browser login failed").await;
        running.shows(" following").await;
        network.reachable.store(true, Ordering::SeqCst);

        // As `ksproxy reconnect cloudflare` does.
        let socket = ksp_base::paths::control_socket_path(&world.env).expect("the socket");
        let sent: Arc<Mutex<Vec<String>>> = Arc::default();
        let keep = sent.clone();
        let asked = tokio::spawn(async move {
            ask_control(&socket, "cloudflare", |message| {
                let told = match message {
                    Message::Login(address) => {
                        browse(&address);
                        "login".to_owned()
                    }
                    Message::Wait => "wait".to_owned(),
                    Message::Line(line) | Message::Error(line) => line,
                    Message::End(_) => return true,
                };
                keep.lock().unwrap_or_else(PoisonError::into_inner).push(told);
                true
            })
            .await
        });
        running.shows("new passphrase for the ksproxy store").await;
        // The command was told to look at the terminal before the question was there.
        let started = Instant::now();
        while !sent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|one| one == "wait")
        {
            assert!(started.elapsed() < DEADLINE, "no wait: {sent:?}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        AtTheQuestion {
            running,
            world,
            sent,
            asked,
            _servers: (auth, server),
        }
    }

    // Ctrl-C stops start from the bottom line, as in Node from any mode: Esc is the key that ends the question alone.
    #[tokio::test(flavor = "multi_thread")]
    async fn esc_at_the_passphrase_of_a_store_that_a_reconnect_makes_cancels_only_the_question() {
        let _one = ONE.lock().await;
        let AtTheQuestion {
            mut running,
            world: _world,
            sent,
            asked,
            _servers,
        } = at_the_question().await;
        running
            .press("\u{1b}", "the login was not remembered: the store is locked")
            .await;
        let asked = tokio::time::timeout(DEADLINE, asked)
            .await
            .expect("an answer")
            .expect("no panic");
        assert_eq!(asked, Asked::End(true));
        let sent = sent.lock().unwrap_or_else(PoisonError::into_inner).clone();
        assert_eq!(sent, ["login", "wait", "mcp cloudflare UP"]);
        assert!(!running.done.is_finished(), "start runs on");
        running.press("q", "stop ksproxy and close every target? y/n").await;
        running.press("y", LEAVE).await;
        running.ended().await;
    }

    // Node runs on its SIGINT before the question that it cancelled is gone on with: nothing of the target is said.
    #[tokio::test(flavor = "multi_thread")]
    async fn ctrl_c_at_the_passphrase_of_a_store_that_a_reconnect_makes_stops_start() {
        let _one = ONE.lock().await;
        for _ in 0..5 {
            let AtTheQuestion {
                mut running,
                world,
                sent,
                asked,
                _servers,
            } = at_the_question().await;
            running.press("\u{3}", LEAVE).await;
            let vault = world.dir.join("s/vault/key.json");
            let err = running.ended().await;
            tokio::time::timeout(DEADLINE, asked)
                .await
                .expect("an answer")
                .expect("no panic");
            let sent = sent.lock().unwrap_or_else(PoisonError::into_inner).clone();
            assert!(!sent.iter().any(|line| line.contains("cloudflare UP")), "{sent:?}");
            let (_, after) = err.rsplit_once(LEAVE).expect("left");
            assert!(!after.contains("cloudflare"), "{after:?}");
            assert!(!vault.exists());
        }
    }

    // The end of the screen leaves the question to the stop of start: that stop must come, whichever way the screen ends.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_screen_that_ends_by_its_own_fault_at_that_question_ends_start() {
        let _one = ONE.lock().await;
        for fault in ["hang-up", "a write that fails", "a panic in a write"] {
            let AtTheQuestion {
                mut running,
                world,
                sent,
                asked,
                _servers,
            } = at_the_question().await;
            let from = Instant::now();
            match fault {
                "hang-up" => running.terminal.typing = File::open("/dev/null").expect("nothing"),
                _ => {
                    let next = if fault == "a write that fails" { FAILS } else { PANICS };
                    running.err.2.columns.store(100, Ordering::SeqCst);
                    running.err.2.next.store(next, Ordering::SeqCst);
                    running.signals.send(Signal::Resize);
                }
            }
            let ended = tokio::time::timeout(DEADLINE, &mut running.done).await;
            let ended = ended
                .unwrap_or_else(|_| panic!("{fault}: start runs on"))
                .expect("no panic");
            assert!(
                from.elapsed() < Duration::from_secs(10),
                "{fault}: {:?}",
                from.elapsed()
            );
            tokio::time::timeout(DEADLINE, asked)
                .await
                .expect("an answer")
                .expect("no panic");
            let sent = sent.lock().unwrap_or_else(PoisonError::into_inner).clone();
            assert!(
                !sent.iter().any(|line| line.contains("cloudflare UP")),
                "{fault}: {sent:?}"
            );
            assert!(!world.dir.join("s/vault/key.json").exists(), "{fault}");
            ended.unwrap_or_else(|error| panic!("{fault}: {error}"));
        }
    }

    // A real signal: the terminal of start must leave it to the stop of start, which listens to it too.
    fn terminate() {
        // SAFETY: kill only takes numbers; the handlers of the signal are in place while a start runs.
        assert_eq!(unsafe { libc::kill(libc::getpid(), libc::SIGTERM) }, 0);
    }

    // What holds after a SIGTERM at a question: the exit code of Node, nothing of the target, the terminal back, no store.
    async fn stopped_as_node(mut running: Running, world: &World, at: &str) {
        let ended = tokio::time::timeout(DEADLINE, &mut running.done).await;
        let code = ended
            .unwrap_or_else(|_| panic!("{at}: start runs on"))
            .expect("no panic");
        assert_eq!(code, Ok(0), "{at}");
        let said = format!("{}{}", running.out.text(), running.err.text());
        let (_, after) = said.split_once("new passphrase").expect("the question");
        assert!(!after.contains("UP"), "{at}: {after:?}");
        assert!(!running.terminal.raw(), "{at}: raw mode is on");
        assert!(!world.dir.join("s/vault/key.json").exists(), "{at}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_sigterm_at_the_passphrase_question_on_the_bottom_line_says_no_up() {
        let _one = ONE.lock().await;
        for _ in 0..5 {
            let AtTheQuestion {
                running,
                world,
                sent,
                asked,
                _servers,
            } = at_the_question().await;
            terminate();
            stopped_as_node(running, &world, "on the bottom line").await;
            tokio::time::timeout(DEADLINE, asked)
                .await
                .expect("an answer")
                .expect("no panic");
            let sent = sent.lock().unwrap_or_else(PoisonError::into_inner).clone();
            assert!(!sent.iter().any(|line| line.contains("UP")), "{sent:?}");
        }
    }

    // The login of the start itself makes the store, before the screen opens.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_sigterm_at_the_passphrase_question_before_the_screen_opens_says_no_up() {
        let _one = ONE.lock().await;
        for _ in 0..10 {
            let auth = auth::AuthServer::new(json!({})).await;
            let tools = json!([{"name": "get_issue", "description": "Get one issue",
                "inputSchema": {"type": "object", "properties": {}}}]);
            let server = mcp::McpHttp::new(json!({"tools": tools, "oauth": {"authServer": auth.issuer}})).await;
            let given = auth.giver();
            server.tokens.lock().unwrap_or_else(PoisonError::into_inner).accept =
                Some(Box::new(move |token: &str| given().iter().any(|one| one == token)));
            let world = World::new(&json!({
                "targets": {
                    "ssh": [{ "name": "web1", "host": "web1.example.com", "allow": ["uptime"] }],
                    "mcp": [{ "name": "cloudflare", "url": server.url, "login": "oauth", "allow": ["get_issue"] }]
                }
            }));
            let mut kinds = ksp_kinds::all();
            kinds.0.retain(|kind| kind.names().key != "mcp");
            kinds
                .0
                .push(Arc::new(McpKind::new(Arc::new(http::Loopback::default()))));
            let opener: Hook = Arc::new(browse);
            let running = run_with(&world, kinds, |host| host.hooks.open_browser = Some(opener));
            running.shows("new passphrase for the ksproxy store").await;
            let started = Instant::now();
            while !running.terminal.raw() {
                assert!(started.elapsed() < DEADLINE, "no raw mode");
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            assert!(!running.err.text().contains(" following"), "the screen is not open yet");
            terminate();
            stopped_as_node(running, &world, "before the screen").await;
        }
    }
}

// The terminal of the screen before it opens is the terminal of start: a question of it is ended by the stop of start,
// never by the signal itself, or what asked could go on before start has heard it.
#[tokio::test(flavor = "multi_thread")]
async fn a_sigterm_alone_ends_no_question_of_the_screens_terminal() {
    let _one = ONE.lock().await;
    let terminal = Terminal::new();
    let kept = Arc::new(Kept::default());
    let io = Io {
        stdout: kept.clone(),
        stderr: kept.clone(),
    };
    let signals = ProcessSignals::listen().expect("listen");
    let mut heard = signals.subscribe();
    let screen = Screen::new(ScreenOptions {
        io,
        env: Env::default(),
        input: Input::from_fd(terminal.side.as_raw_fd()),
        signals,
        label: "default".to_owned(),
        several: false,
        serves: "--all".to_owned(),
        verbose: false,
        kinds: Arc::new(ksp_kinds::all()),
    });
    let asks = screen.terminal();
    let asked = asks.clone();
    let mut question = tokio::spawn(async move { asked.exclusive(true).await.ask("secret: ", None).await });
    let started = Instant::now();
    while !kept.text().contains("secret: ") {
        assert!(started.elapsed() < DEADLINE, "no question");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // SAFETY: kill only takes numbers; the signals of the process are listened to.
    assert_eq!(unsafe { libc::kill(libc::getpid(), libc::SIGTERM) }, 0);
    while heard.recv().await.expect("a signal") != Signal::Terminate {}
    let ended = tokio::time::timeout(Duration::from_millis(300), &mut question).await;
    assert!(ended.is_err(), "the signal ended the question");
    asks.stop();
    let answer = tokio::time::timeout(DEADLINE, question)
        .await
        .expect("an end")
        .expect("no panic");
    assert!(answer == Typed::Cancelled);
    assert!(!terminal.raw());
}
