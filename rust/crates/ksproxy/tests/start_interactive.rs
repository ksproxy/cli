//! test/start-interactive-cli.test.js, with the program as a process of its own on a terminal of its own.

// openpty and the window size are libc's.
#![allow(unsafe_code)]

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ksp_base::{Env, exec};

const FULL: &str = "\u{1b}[?1049h";
const LEAVE: &str = "\u{1b}[?1049l";
const PROGRAM: &str = env!("CARGO_BIN_EXE_ksproxy");
const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
// Generous: only so that a fault fails the test instead of hanging it.
const DEADLINE: Duration = Duration::from_secs(120);

// The folders of one test, under /tmp so that the paths of the sockets stay short.
struct World {
    base: PathBuf,
    env: Env,
}

impl World {
    fn new(name: &str) -> World {
        let base = PathBuf::from(format!("/tmp/ks-si-{}-{name}", tmp_names::tag()));
        std::fs::remove_dir_all(&base).ok();
        std::fs::create_dir(&base).expect("the folder");
        let base = base.canonicalize().expect("a real path");
        let folder = |name: &str| {
            let folder = base.join(name);
            std::fs::create_dir(&folder).expect("a folder");
            folder.to_string_lossy().into_owned()
        };
        let (config, home) = (folder("cfg"), folder("home"));
        let inventory = r#"{"ssh": [{"name": "web1", "host": "web1.example.com", "description": "web box",
            "allow": ["uptime", "fail", "cat *"]}]}"#;
        std::fs::write(format!("{config}/inventory.json"), inventory).expect("the inventory");
        let mut env: Env = std::env::vars().collect();
        env.remove("NO_COLOR");
        env.remove("XDG_DATA_HOME");
        for (name, value) in [
            ("HOME", home),
            ("KSPROXY_CONFIG_DIR", config),
            ("KSPROXY_STATE_DIR", format!("{}/st", base.display())),
            ("KSPROXY_SSH", format!("{ROOT}/test/fixtures/fake-ssh.js")),
            ("KSPROXY_HEALTH_MS", "200".to_owned()),
            ("TERM", "xterm".to_owned()),
        ] {
            env.insert(name.to_owned(), value);
        }
        World { base, env }
    }

    fn file(&self, name: &str) -> String {
        format!("{}/{name}", self.base.display())
    }

    // A named project with the same inventory.
    fn project(&self, name: &str) {
        std::fs::create_dir_all(self.file("cfg/projects")).expect("the folder");
        std::fs::copy(
            self.file("cfg/inventory.json"),
            self.file(&format!("cfg/projects/{name}.json")),
        )
        .expect("copy");
    }

    // Runs the program with no terminal: its exit code and what it wrote.
    fn run(&self, args: &[&str], env: &Env) -> (i32, String, String) {
        let output = exec::command(PROGRAM, env)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .expect("the program runs");
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        (
            output.status.code().unwrap_or(-1),
            text(&output.stdout),
            text(&output.stderr),
        )
    }

    fn open(&self, args: &[&str]) -> Session {
        Session::start(args, &self.env)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.base).ok();
    }
}

// The program on a terminal of 100 by 20, or as wide as a test asks. What it writes is read all the time, so that it never waits for the reader.
struct Session {
    child: Child,
    own: File,
    written: Arc<Mutex<Vec<u8>>>,
}

impl Session {
    fn start(args: &[&str], env: &Env) -> Session {
        Session::wide(100, args, env)
    }

    fn wide(columns: u16, args: &[&str], env: &Env) -> Session {
        let (mut own, mut other) = (0, 0);
        let size = libc::winsize {
            ws_row: 20,
            ws_col: columns,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let null = std::ptr::null_mut::<libc::termios>();
        // SAFETY: openpty writes the two descriptors, reads the size, and takes null for a name and modes.
        let failed = unsafe {
            libc::openpty(
                &raw mut own,
                &raw mut other,
                std::ptr::null_mut(),
                null.cast(),
                (&raw const size).cast_mut(),
            )
        };
        assert_eq!(failed, 0, "no terminal");
        // SAFETY: both descriptors are new, and each is owned here once.
        let (own, other) = unsafe { (File::from_raw_fd(own), OwnedFd::from_raw_fd(other)) };
        // SAFETY: only sets the flag, so that the program does not hold the reading end of its own terminal.
        unsafe { libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(&own), libc::F_SETFD, libc::FD_CLOEXEC) };
        let stream = || Stdio::from(other.try_clone().expect("a descriptor"));
        let child = exec::command(PROGRAM, env)
            .args(args)
            .stdin(stream())
            .stdout(stream())
            .stderr(stream())
            .spawn()
            .expect("the program runs");
        drop(other);
        let written = Arc::new(Mutex::new(Vec::new()));
        let (into, mut from) = (written.clone(), own.try_clone().expect("a descriptor"));
        std::thread::spawn(move || {
            let mut piece = [0; 4096];
            while let Ok(read @ 1..) = from.read(&mut piece) {
                let mut all = into.lock().unwrap_or_else(PoisonError::into_inner);
                all.extend_from_slice(&piece[..read]);
            }
        });
        Session { child, own, written }
    }

    // What was written so far, with the line ends of the terminal taken back.
    fn text(&self) -> String {
        let all = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&all).replace("\r\n", "\n")
    }

    fn wait_for(&mut self, what: &str, done: impl Fn(&str) -> bool) {
        let started = Instant::now();
        // Some more looks after the end of the program: what it wrote may still be on the way.
        let mut after_end = 0;
        while !done(&self.text()) {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                after_end += 1;
            }
            let waiting = after_end < 100 && started.elapsed() < DEADLINE;
            assert!(waiting, "no {what}: {:?}", self.text());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn shows(&mut self, what: &str) {
        self.wait_for(what, |text| text.contains(what));
    }

    fn press(&mut self, keys: &str) {
        self.own.write_all(keys.as_bytes()).expect("a key");
        self.own.flush().expect("a key");
    }

    // Presses a and waits for the text of the box: what the terminal got since then.
    fn boxed(&mut self, what: &str) -> String {
        let from = self.text().len();
        self.press("a");
        self.wait_for(what, |text| text[from..].contains(what));
        let since = self.text()[from..].to_owned();
        assert!(!since.contains(LEAVE), "the full screen stays");
        since
    }

    // Ends the process of the page of --view, the one child of this start that stays, and waits until the box of a,
    // which is open, says so.
    fn page_ends(&mut self) {
        let from = self.text().len();
        let env: Env = std::env::vars().collect();
        let pid = self.child.id().to_string();
        let killed = exec::command("pkill", &env).args(["-9", "-P", &pid]).status();
        assert!(killed.expect("pkill").success(), "no page process");
        self.wait_for("ended", |text| text[from..].contains("  ended"));
    }

    fn end(mut self) -> i32 {
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().expect("the program") {
                return status.code().unwrap_or(-1);
            }
            assert!(started.elapsed() < DEADLINE, "no end: {:?}", self.text());
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // A test that failed leaves a program that runs: it is asked to stop first, so that it ends its own programs.
        if matches!(self.child.try_wait(), Ok(None)) {
            if let Ok(pid) = i32::try_from(self.child.id()) {
                // SAFETY: the pid is of a child that has not been waited for.
                unsafe { libc::kill(pid, libc::SIGTERM) };
            }
            let started = Instant::now();
            while matches!(self.child.try_wait(), Ok(None)) && started.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(20));
            }
            self.child.kill().ok();
            self.child.wait().ok();
        }
    }
}

fn others(serves: &str) -> String {
    format!("  ksproxy expose {serves} --listen HOST:PORT")
}

#[test]
fn interactive_needs_a_terminal_and_has_no_log_format() {
    let world = World::new("usage");
    let (code, _, err) = world.run(&["start", "--all", "--interactive", "--log-format", "json"], &world.env);
    assert_eq!(code, 2);
    assert!(err.contains("--interactive cannot be used with --log-format"), "{err}");
    let (code, _, err) = world.run(&["start", "--all", "--interactive"], &world.env);
    assert_eq!(code, 2);
    assert!(err.starts_with("--interactive needs a terminal\n"), "{err}");
    let mut dumb = world.env.clone();
    dumb.insert("TERM".to_owned(), "dumb".to_owned());
    let mut session = Session::start(&["start", "--all", "--interactive"], &dumb);
    session.shows("--interactive needs a terminal\n");
    assert!(!session.text().contains(FULL));
    assert_eq!(session.end(), 2);
    let (_, out, err) = world.run(&["--help"], &world.env);
    assert!(format!("{out}{err}").contains("[-i|--interactive]"));
}

#[test]
fn i_is_the_short_form_for_start_only() {
    let world = World::new("short");
    for args in [["--log-format", "json"].as_slice(), &[]] {
        let answer = |flag| world.run(&[["start", "--all", flag].as_slice(), args].concat(), &world.env);
        assert_eq!(answer("-i"), answer("--interactive"));
    }
    let (_, _, err) = world.run(&["start", "--all", "-i", "--log-format", "json"], &world.env);
    assert_eq!(
        err.lines().next(),
        Some("--interactive cannot be used with --log-format")
    );
    for command in ["doctor", "status", "list", "check"] {
        let (long_code, _, long) = world.run(&[command, "--interactive"], &world.env);
        let (code, _, short) = world.run(&[command, "-i"], &world.env);
        assert_eq!(code, long_code, "{command}");
        let first = |text: &str| text.lines().next().unwrap_or_default().to_owned();
        assert_eq!(first(&short), first(&long).replace("--interactive", "-i"), "{command}");
    }
    let (_, _, err) = world.run(&["doctor", "-i"], &world.env);
    assert!(err.starts_with("unknown option for doctor: -i\n"), "{err}");
}

#[test]
fn the_normal_screen_first_then_the_full_one_and_closing_after_it() {
    let mut world = World::new("full");
    // An ssh that says a line on standard error: it is a line of the normal screen, never written by the ssh itself.
    let noisy = world.file("noisy-ssh.sh");
    let script = format!(
        "#!/bin/sh\ncase \" $* \" in *\" -M \"*) echo 'Warning: from the ssh of web1' >&2;; esac\n\
         exec '{ROOT}/test/fixtures/fake-ssh.js' \"$@\"\n"
    );
    std::fs::write(&noisy, script).expect("the script");
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&noisy, mode).expect("the mode");
    world.env.insert("KSPROXY_SSH".to_owned(), noisy);
    let mut session = world.open(&["start", "--all", "--interactive"]);
    session.shows(FULL);
    let before = session.text();
    let before = before.split(FULL).next().unwrap_or_default();
    assert!(before.contains("Leave this running"), "{before}");
    assert!(before.contains("ssh: Warning: from the ssh of web1\n"), "{before}");
    session.shows("web1");
    let entry = r#"{"ts":"2026-01-02T03:04:05.000Z","kind":"ssh","target":"web1","decision":"allowed","callId":"eeeeeeeeeeeeeeee","command":"uptime","event":"call_start"}"#;
    let mut log = std::fs::OpenOptions::new()
        .append(true)
        .open(world.file("st/logs/audit.log"))
        .expect("the log");
    writeln!(log, "{entry}").expect("the entry");
    session.shows("STARTED");
    session.press("\u{3}");
    session.wait_for("CLOSING after the full screen", |text| {
        text.rsplit_once(LEAVE)
            .is_some_and(|(_, after)| after.contains("CLOSING"))
    });
    assert!(!session.text().contains("tail"));
    assert_eq!(session.end(), 0);
}

#[test]
fn through_start_many_the_screen_opens_once_and_q_then_y_stops() {
    let world = World::new("many");
    let mut session = world.open(&["start", "--all-projects", "--all", "--interactive"]);
    session.shows(FULL);
    session.press("q");
    session.shows("stop ksproxy and close every target? y/n");
    session.press("y");
    session.shows(LEAVE);
    assert_eq!(session.text().split(FULL).count(), 2);
    assert_eq!(session.end(), 0);
}

#[test]
fn the_screen_has_the_target_and_the_command_for_this_machine() {
    let world = World::new("told");
    let mut session = world.open(&["start", "--all", "-i"]);
    session.shows(FULL);
    session.press("\tv");
    // The box of the target: what start told of it.
    session.shows("allow:");
    session.press("v");
    let page = session.boxed("in a second terminal");
    assert!(page.contains("  ksproxy mcp-template claude"), "{page}");
    assert!(page.contains("  none (start with --view)"), "{page}");
    session.press("\u{3}");
    assert_eq!(session.end(), 0);
}

#[test]
fn a_shows_the_page_of_view_and_the_lines_of_a_named_project() {
    let world = World::new("view");
    world.project("shop");
    let mut session = world.open(&["start", "--all", "-i", "--view", "--project", "shop"]);
    session.shows(FULL);
    let page = session.boxed("in a second terminal");
    assert!(page.contains(&others("--project shop --all")), "{page}");
    assert!(page.contains("  http://127.0.0.1:"), "{page}");
    assert!(page.contains("/#k="), "{page}");
    assert!(page.contains("  ksproxy mcp-template claude --project shop"), "{page}");
    session.page_ends();
    session.press("\u{3}");
    assert_eq!(session.end(), 0);
}

#[test]
fn a_shows_the_page_of_every_project_and_no_token() {
    let world = World::new("all");
    let mut session = world.open(&["start", "--all-projects", "--all", "-i", "--view"]);
    session.shows(FULL);
    let page = session.boxed("in a second terminal");
    assert!(page.contains(&others("--all-projects --all")), "{page}");
    assert!(page.contains("  http://127.0.0.1:"), "{page}");
    assert!(page.contains("  ksproxy mcp-template claude --all-projects"), "{page}");
    assert!(!page.contains("Token") && !page.contains("Bearer"), "{page}");
    session.page_ends();
    session.press("\u{3}");
    assert_eq!(session.end(), 0);
}

#[test]
fn a_shows_the_expose_line_of_a_list_of_projects_and_of_the_default() {
    for (name, flags, serves) in [
        (
            "list",
            ["--project", "default,shop"].as_slice(),
            "--project default,shop --all",
        ),
        ("plain", &[], "--all"),
    ] {
        let world = World::new(name);
        world.project("shop");
        let mut session = world.open(&[["start", "--all", "-i"].as_slice(), flags].concat());
        session.shows(FULL);
        session.boxed(&others(serves));
        session.press("\u{3}");
        assert_eq!(session.end(), 0);
    }
}

// Waits for the leaves history and log.
#[test]
fn h_shows_the_earlier_rows_of_the_log_written_with_v() {
    let world = World::new("earlier");
    std::fs::create_dir_all(world.file("st/logs")).expect("the folder");
    let entry = r#"{"ts":"2026-01-02T03:04:05.000Z","kind":"ssh","target":"web1","decision":"allowed","callId":"abababababababab","command":"earlier-call","event":"call","exitCode":0,"rule":"earlier-rule"}"#;
    std::fs::write(world.file("st/logs/audit.log"), format!("{entry}\n")).expect("the log");
    let mut session = Session::wide(140, &["start", "--all", "--interactive", "-v"], &world.env);
    session.shows(FULL);
    assert!(!session.text().contains("earlier-call"));
    session.press("h");
    session.shows("earlier-call  (rule: earlier-rule)");
    session.press("\u{3}");
    assert_eq!(session.end(), 0);
}
