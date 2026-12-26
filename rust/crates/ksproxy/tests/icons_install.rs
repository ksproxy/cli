//! The four tests of the font of the icons in test/start-interactive-cli.test.js, with the program as a process of its
//! own on a terminal of its own, and the cases of test/install-icons.test.js that need a umask of their own. Every run
//! has a HOME in the folder of its test, and no XDG_DATA_HOME but the one that the test sets in that folder.

// openpty, kill and the window size are libc's.
#![allow(unsafe_code)]

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ksp_base::{Env, exec};

const FULL: &str = "\u{1b}[?1049h";
const INSTALLED: &str = "installed the font for the icons: ";
const PROGRAM: &str = env!("CARGO_BIN_EXE_ksproxy");
const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
// Generous: only so that a fault fails the test instead of hanging it.
const DEADLINE: Duration = Duration::from_secs(120);

struct World {
    base: PathBuf,
    env: Env,
}

impl World {
    fn new(name: &str) -> World {
        let base = PathBuf::from(format!("/tmp/ks-ic-{}-{name}", tmp_names::tag()));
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
            "allow": ["uptime"]}]}"#;
        std::fs::write(format!("{config}/inventory.json"), inventory).expect("the inventory");
        let mut env = Env::from_process();
        for name in ["NO_COLOR", "XDG_DATA_HOME", "XDG_CONFIG_HOME"] {
            env.remove(name);
        }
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

    fn home(&self) -> String {
        self.env["HOME"].clone()
    }

    // Where a start of this platform puts the font when XDG_DATA_HOME is not set.
    fn font(&self) -> String {
        let folder = if cfg!(target_os = "macos") {
            "Library/Fonts"
        } else {
            ".local/share/fonts"
        };
        format!("{}/{folder}/ksproxy-icons.ttf", self.home())
    }

    fn no_font_folder(&self) {
        for name in [".local", "Library"] {
            let path = format!("{}/{name}", self.home());
            assert!(!Path::new(&path).exists(), "{path}");
        }
    }

    fn open(&self, args: &[&str]) -> Session {
        Session::start(PROGRAM, args, &self.env, &[])
    }

    // The program with a umask of its own.
    fn open_with_umask(&self, umask: &str, args: &[&str]) -> Session {
        let script = format!("umask {umask}; exec \"$0\" \"$@\"");
        let words = [&["-c", &script, PROGRAM], args].concat();
        Session::start("sh", &words, &self.env, &[])
    }

    fn run(&self, args: &[&str]) -> (i32, String) {
        let output = exec::command(PROGRAM, &self.env)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .expect("the program runs");
        let all = [output.stdout, output.stderr].concat();
        (
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&all).into_owned(),
        )
    }

    // A `start -i` up to its full screen, then Ctrl-C: all that the terminal got.
    fn screen(&self) -> String {
        screen_of(self.open(&["start", "--all", "-i"]))
    }
}

fn screen_of(mut session: Session) -> String {
    session.wait_for("the full screen", |text| text.contains(FULL));
    // The screen writes this before it sets raw mode: a Ctrl-C typed in between would be lost.
    session.wait_for_raw();
    session.press("\u{3}");
    let written = session.written.clone();
    assert_eq!(session.end(), 0);
    let all = written.lock().unwrap_or_else(PoisonError::into_inner);
    String::from_utf8_lossy(&all).replace("\r\n", "\n")
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.base).ok();
    }
}

// The program on a terminal of 100 by 20. What it writes is read all the time, so that it never waits for the reader.
struct Session {
    child: Child,
    own: File,
    written: Arc<Mutex<Vec<u8>>>,
}

impl Session {
    fn start(program: &str, args: &[&str], env: &Env, raw: &[(&str, OsString)]) -> Session {
        let (mut own, mut other) = (0, 0);
        let size = libc::winsize {
            ws_row: 20,
            ws_col: 100,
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
        unsafe { libc::fcntl(own.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        let stream = || Stdio::from(other.try_clone().expect("a descriptor"));
        let mut command = exec::command(program, env);
        command.args(args).stdin(stream()).stdout(stream()).stderr(stream());
        for (name, value) in raw {
            command.env(name, value);
        }
        let child = command.spawn().expect("the program runs");
        drop(other);
        // The command holds the descriptors of the terminal of the program.
        drop(command);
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

    fn text(&self) -> String {
        let all = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&all).replace("\r\n", "\n")
    }

    fn wait_for(&mut self, what: &str, done: impl Fn(&str) -> bool) {
        let started = Instant::now();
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

    fn wait_for_raw(&self) {
        let started = Instant::now();
        loop {
            // SAFETY: a termios of zeroes is a valid value, and tcgetattr writes it.
            let mut modes: libc::termios = unsafe { std::mem::zeroed() };
            // SAFETY: the descriptor of the terminal is open, and the modes are written into a value of the right type.
            let read = unsafe { libc::tcgetattr(self.own.as_raw_fd(), &raw mut modes) };
            if read == 0 && modes.c_lflag & libc::ICANON == 0 {
                return;
            }
            assert!(started.elapsed() < DEADLINE, "no raw mode: {:?}", self.text());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn press(&mut self, keys: &str) {
        self.own.write_all(keys.as_bytes()).expect("a key");
        self.own.flush().expect("a key");
    }

    fn signal(&self, signal: i32) {
        let pid = i32::try_from(self.child.id()).expect("a pid");
        // SAFETY: the pid is of a child that has not been waited for.
        unsafe { libc::kill(pid, signal) };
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
        if matches!(self.child.try_wait(), Ok(None)) {
            self.signal(libc::SIGTERM);
            let started = Instant::now();
            while matches!(self.child.try_wait(), Ok(None)) && started.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(20));
            }
            self.child.kill().ok();
            self.child.wait().ok();
        }
    }
}

fn source() -> Vec<u8> {
    std::fs::read(format!("{ROOT}/src/start-screen/icons.ttf")).expect("the font")
}

fn installs_once(world: &World, file: &str) {
    let first = world.screen();
    assert_eq!(first.matches(INSTALLED).count(), 1, "{first:?}");
    assert!(first.contains(&format!("{INSTALLED}{file}\n")), "{first:?}");
    assert!(first.find(INSTALLED) < first.find(FULL));
    assert_eq!(std::fs::read(file).expect("the font"), source());
    let before = std::fs::metadata(file).expect("there");
    assert!(before.is_file());
    assert!(!world.screen().contains(INSTALLED));
    assert_eq!(std::fs::metadata(file).expect("there").ino(), before.ino());
}

#[test]
fn start_i_installs_the_font_once_says_so_before_the_screen_and_not_again() {
    let world = World::new("once");
    installs_once(&world, &world.font());
}

#[test]
fn with_xdg_data_home_the_font_goes_there() {
    let mut world = World::new("xdg");
    let data = format!("{}/data/", world.home());
    world.env.insert("XDG_DATA_HOME".to_owned(), data);
    let file = if cfg!(target_os = "macos") {
        world.font()
    } else {
        format!("{}/data/fonts/ksproxy-icons.ttf", world.home())
    };
    installs_once(&world, &file);
    if !cfg!(target_os = "macos") {
        world.no_font_folder();
    }
}

#[test]
fn only_start_i_installs_the_font() {
    let world = World::new("only");
    for args in [
        ["list"].as_slice(),
        &["status"],
        &["doctor"],
        &["mcp-template", "claude"],
        &["start", "--all", "-i", "--log-format", "json"],
        &["start", "--all", "-i"],
    ] {
        let (_, written) = world.run(args);
        assert!(!written.contains(INSTALLED), "{args:?}");
    }
    let mut session = world.open(&["start", "--all"]);
    session.wait_for("start to be ready", |text| text.contains("Leave this running"));
    session.signal(libc::SIGINT);
    let written = session.written.clone();
    assert_eq!(session.end(), 0);
    let all = written.lock().unwrap_or_else(PoisonError::into_inner);
    assert!(!String::from_utf8_lossy(&all).contains(INSTALLED));
    world.no_font_folder();
    // The same world installs it with `-i` and a terminal.
    assert!(world.screen().contains(INSTALLED));
}

#[test]
fn a_start_i_that_ends_before_the_screen_opens_installs_no_font() {
    let cases: [(&[&str], bool); 3] = [
        (&["start", "--local", "nope", "-i"], false),
        (&["start", "--all", "-i"], true),
        (&["start", "--project", "nosuch", "--all", "-i"], false),
    ];
    for (at, (args, without_inventory)) in cases.into_iter().enumerate() {
        let world = World::new(&format!("early{at}"));
        let inventory = world.base.join("cfg/inventory.json");
        let kept = std::fs::read(&inventory).expect("the inventory");
        if without_inventory {
            std::fs::remove_file(&inventory).expect("removed");
        }
        let session = world.open(args);
        let written = session.written.clone();
        assert_ne!(session.end(), 0, "{args:?}");
        let all = written.lock().unwrap_or_else(PoisonError::into_inner);
        let all = String::from_utf8_lossy(&all);
        assert!(!all.contains(INSTALLED) && !all.contains(FULL), "{args:?}: {all:?}");
        world.no_font_folder();
        std::fs::write(&inventory, kept).expect("the inventory");
        assert!(world.screen().contains(INSTALLED));
    }
}

#[test]
fn the_line_about_the_font_has_no_control_character_of_the_folder_name() {
    let mut world = World::new("control");
    let data = format!("{}/da\u{1b}[31m\nta", world.home());
    world.env.insert("XDG_DATA_HOME".to_owned(), data);
    if cfg!(target_os = "macos") {
        // XDG_DATA_HOME is not read there: the home folder has the name.
        let home = world.env.remove("XDG_DATA_HOME").expect("set");
        std::fs::create_dir_all(&home).expect("the folder");
        world.env.insert("HOME".to_owned(), home);
    }
    let written = world.screen();
    let from = written.find(INSTALLED).expect("the line");
    let to = from + written[from..].find("ksproxy-icons.ttf").expect("its end");
    let line = &written[from..to];
    assert!(line.contains("da\\u001b[31m\\u000ata"), "{line:?}");
    assert!(!line.contains('\u{1b}') && !line.contains('\n'), "{line:?}");
}

#[test]
fn modes_are_those_of_node_under_a_tight_and_an_empty_umask() {
    // The folder that holds the font is 0755 and the font 0644 whatever the umask is; the folders above keep the umask.
    for (umask, above) in [("077", 0o700), ("000", 0o777)] {
        let world = World::new(&format!("umask{umask}"));
        assert!(screen_of(world.open_with_umask(umask, &["start", "--all", "-i"])).contains(INSTALLED));
        let file = PathBuf::from(world.font());
        let mode = |path: &Path| std::fs::metadata(path).expect("there").mode() & 0o7777;
        let folder = file.parent().expect("the folder");
        assert_eq!(mode(&file), 0o644, "{umask}");
        assert_eq!(mode(folder), 0o755, "{umask}");
        assert_eq!(mode(folder.parent().expect("above")), above, "{umask}");
        let names: Vec<_> = std::fs::read_dir(folder)
            .expect("the folder")
            .map(|entry| entry.expect("an entry").file_name())
            .collect();
        assert_eq!(names, ["ksproxy-icons.ttf"], "{umask}");
    }
}

#[test]
fn a_variable_that_is_not_utf_8_is_read_as_node_reads_it() {
    let world = World::new("bytes");
    let name = if cfg!(target_os = "macos") {
        "HOME"
    } else {
        "XDG_DATA_HOME"
    };
    let value = [world.home().as_bytes(), b"/h\xff\xc3("].concat();
    let session = Session::start(
        PROGRAM,
        &["start", "--all", "-i"],
        &world.env,
        &[(name, OsString::from_vec(value))],
    );
    assert!(screen_of(session).contains(INSTALLED));
    // Each byte that is no UTF-8 is U+FFFD in the name of the folder.
    let made = format!("{}/h\u{fffd}\u{fffd}(", world.home());
    assert!(Path::new(&made).is_dir(), "{made}");
}
