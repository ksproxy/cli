//! The picker on the standard input of a real process, with a pipe and with a terminal: each test runs this program
//! again, as `child` alone.

#![cfg(unix)]
#![allow(unsafe_code)]

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::{Env, exec, session};
use ksp_inventory::select::{Item, checkbox};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

const CHILD: &str = "KSP_PICKER_CHILD";
const NEXT: &str = "KSP_PICKER_NEXT";

#[tokio::test]
async fn child() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let items = ["alpha", "beta"].map(|label| Item {
        label: label.into(),
        hint: None,
    });
    // As the program does first of all: its list ends what it started on a signal, unless a part claims the signal.
    let _list = ksp_base::started::open_list(&Env::from_process()).expect("the list");
    let got = checkbox("Pick", &items).await;
    println!("GOT {got:?}");
    if std::env::var_os(NEXT).is_some() {
        // The next question of the program: it must get what is typed after the picker.
        // It is not asked at once: nothing of the picker may take the line meanwhile.
        std::thread::sleep(Duration::from_millis(200));
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).expect("a line");
        println!("NEXT {line:?}");
    }
}

fn command() -> tokio::process::Command {
    let mut env = Env::from_process();
    env.insert(CHILD.into(), "1".into());
    let state = std::env::temp_dir().join(format!("ksp-picker-{}", tmp_names::tag()));
    env.insert("KSPROXY_STATE_DIR".into(), state.to_str().expect("a path").into());
    let program = std::env::current_exe().expect("this program");
    let mut command: tokio::process::Command = exec::command(program.to_str().expect("a path"), &env).into();
    command.args(["child", "--exact", "--nocapture"]).kill_on_drop(true);
    command
}

// One at a time with the others: a child holds the pipes of its neighbours until it runs its own file.
fn spawn(command: &mut tokio::process::Command) -> tokio::process::Child {
    ksp_base::started::spawn_alone(|| command.spawn()).expect("the child")
}

fn got(output: &[u8]) -> String {
    let text = String::from_utf8_lossy(output);
    let line = text
        .lines()
        .find_map(|line| line.split_once("GOT ").map(|(_, got)| got));
    line.unwrap_or_else(|| panic!("no answer: {text}")).to_owned()
}

#[tokio::test]
async fn numbers_from_a_pipe() {
    for (input, expected) in [("2\n", "Ok(Some([1]))"), ("", "Ok(None)")] {
        let mut command = command();
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = spawn(&mut command);
        let mut stdin = child.stdin.take().expect("a pipe");
        stdin.write_all(input.as_bytes()).await.expect("written");
        drop(stdin);
        let done = child.wait_with_output().await.expect("the end");
        assert_eq!(got(&done.stdout), expected, "{input:?}");
        assert!(String::from_utf8_lossy(&done.stderr).contains("  2) beta\n"));
    }
}

// macOS waits about 600 ms at the close of a terminal with output that nobody read, and a program started meanwhile
// keeps its pipes open as long: so what is unread is dropped before the terminal closes, also in a test that fails.
struct Quiet(OwnedFd);

impl Drop for Quiet {
    fn drop(&mut self) {
        // SAFETY: tcflush only drops what a terminal has queued; for one that is gone it answers -1.
        unsafe { libc::tcflush(self.0.as_raw_fd(), libc::TCIOFLUSH) };
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_terminal_of_a_test_closes_with_nothing_unread() {
    let (screen, side, quiet) = terminal(80);
    let mut into = std::fs::File::from(side.try_clone().expect("the terminal"));
    std::io::Write::write_all(&mut into, b"never read\n").expect("written");
    let mut asked = libc::pollfd {
        fd: screen.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: poll reads and writes the one entry, and returns within its time.
    assert_eq!(
        unsafe { libc::poll(&raw mut asked, 1, 10_000) },
        1,
        "the output has come"
    );
    drop(quiet);
    asked.revents = 0;
    // SAFETY: poll reads and writes the one entry, and with a time of 0 it returns at once.
    assert_eq!(unsafe { libc::poll(&raw mut asked, 1, 0) }, 0, "output is left");
}

// The two ends of a new terminal. The third is bound with them, so that it goes first.
fn terminal(columns: u16) -> (std::fs::File, OwnedFd, Quiet) {
    let (mut own, mut other) = (0, 0);
    let mut size = libc::winsize {
        ws_row: 24,
        ws_col: columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let name = std::ptr::null_mut();
    let modes = std::ptr::null_mut();
    // SAFETY: openpty writes the two descriptors, and takes null for a name and modes.
    let failed = unsafe { libc::openpty(&raw mut own, &raw mut other, name, modes, &raw mut size) };
    assert_eq!(failed, 0, "a terminal");
    // SAFETY: both are new descriptors that nothing else owns.
    let (screen, side) = unsafe { (std::fs::File::from_raw_fd(own), OwnedFd::from_raw_fd(other)) };
    let quiet = Quiet(side.try_clone().expect("the terminal"));
    (screen, side, quiet)
}

fn echoes(terminal: &OwnedFd) -> bool {
    // SAFETY: termios is a plain C struct; all zeros is a value of it.
    let mut modes: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: tcgetattr writes into the struct that the pointer names.
    assert_eq!(unsafe { libc::tcgetattr(terminal.as_raw_fd(), &raw mut modes) }, 0);
    modes.c_lflag & libc::ECHO != 0
}

// What the terminal shows, read as it comes.
fn drain(screen: &std::fs::File) -> Arc<Mutex<Vec<u8>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut reader = screen.try_clone().expect("the terminal");
    let into = seen.clone();
    std::thread::spawn(move || {
        let mut piece = [0; 1024];
        while let Ok(length @ 1..) = reader.read(&mut piece) {
            into.lock().expect("the screen").extend_from_slice(&piece[..length]);
        }
    });
    seen
}

async fn wait_for(seen: &Mutex<Vec<u8>>, text: &str) {
    let start = Instant::now();
    while !String::from_utf8_lossy(&seen.lock().expect("the screen")).contains(text) {
        assert!(start.elapsed() < Duration::from_secs(20), "no {text:?} on the screen");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn keys_from_a_terminal_and_a_signal() {
    for (keys, expected) in [(Some("j \r"), "Ok(Some([1]))"), (None, "Ok(None)")] {
        let (mut screen, other, _quiet) = terminal(80);
        let mut command = command();
        let end = || Stdio::from(other.try_clone().expect("the terminal"));
        command.stdin(end()).stderr(end()).stdout(Stdio::piped());
        let mut child = spawn(&mut command);
        let pid = i32::try_from(child.id().expect("a pid")).expect("a pid");
        let seen = drain(&screen);
        wait_for(&seen, "q cancels)").await;
        assert!(!echoes(&other), "raw mode");
        match keys {
            Some(keys) => screen.write_all(keys.as_bytes()).expect("typed"),
            None => session::signal(pid, libc::SIGTERM).expect("the child runs"),
        }
        let mut stdout = child.stdout.take().expect("a pipe");
        let mut said = Vec::new();
        let (_, status) = tokio::join!(
            tokio::io::AsyncReadExt::read_to_end(&mut stdout, &mut said),
            child.wait()
        );
        assert!(status.expect("the end").success());
        assert_eq!(got(&said), expected, "{keys:?}");
        assert!(echoes(&other), "the mode is taken back");
        wait_for(&seen, "\x1b[?25h").await;
    }
}

// The picker reads nothing after its answer, and nothing of it is left reading: what is typed next is the next
// question's, at once or much later.
#[tokio::test]
async fn what_is_typed_after_the_picker_is_the_next_question_s() {
    for pause in [5, 30, 5, 30, 5, 30, 5, 30, 500, 500] {
        let (mut screen, other, _quiet) = terminal(80);
        let mut command = command();
        command.env(NEXT, "1");
        let end = || Stdio::from(other.try_clone().expect("the terminal"));
        command.stdin(end()).stderr(end()).stdout(Stdio::piped());
        let mut child = spawn(&mut command);
        let seen = drain(&screen);
        wait_for(&seen, "q cancels)").await;
        screen.write_all(b"\r").expect("typed");
        tokio::time::sleep(Duration::from_millis(pause)).await;
        screen.write_all(b"abc\n").expect("typed");
        let mut stdout = child.stdout.take().expect("a pipe");
        let mut said = Vec::new();
        let ended = async {
            tokio::join!(
                tokio::io::AsyncReadExt::read_to_end(&mut stdout, &mut said),
                child.wait()
            )
        };
        let ended = tokio::time::timeout(Duration::from_secs(5), ended).await;
        assert!(
            ended.is_ok(),
            "the next question never got the line, typed {pause} ms after"
        );
        let said = String::from_utf8_lossy(&said);
        assert!(said.contains(r#"NEXT "abc\n""#), "{pause} ms: {said}");
    }
}

#[tokio::test]
async fn an_input_that_cannot_be_read_fails_the_picker() {
    let mut command = command();
    let folder = std::fs::File::open("/").expect("the root folder");
    command
        .stdin(Stdio::from(folder))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let done = tokio::time::timeout(Duration::from_secs(20), spawn(&mut command).wait_with_output());
    let done = done.await.expect("the child ends").expect("the end");
    let got = got(&done.stdout);
    assert!(got.starts_with("Err(\"EISDIR"), "{got}");
}

#[tokio::test]
async fn the_rows_are_cut_to_the_width_of_the_terminal() {
    let (mut screen, other, _quiet) = terminal(30);
    let mut command = command();
    let end = || Stdio::from(other.try_clone().expect("the terminal"));
    command.stdin(end()).stderr(end()).stdout(Stdio::piped());
    let child = spawn(&mut command);
    let seen = drain(&screen);
    // One sign less than the terminal is wide.
    wait_for(&seen, "\n(up/down or j/k move, space t\r\n").await;
    screen.write_all(b"q").expect("typed");
    let done = child.wait_with_output().await.expect("the end");
    assert_eq!(got(&done.stdout), "Ok(None)");
}
