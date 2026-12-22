//! The picker on the standard input of a real process, with a pipe and with a terminal: each test runs this program
//! again, as `child` alone.

#![cfg(unix)]
#![allow(unsafe_code)]

use ksp_base::{Env, exec, session};
use ksp_inventory::select::{Item, checkbox};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

const CHILD: &str = "KSP_PICKER_CHILD";

#[tokio::test]
async fn child() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let items = ["alpha", "beta"].map(|label| Item {
        label: label.into(),
        hint: None,
    });
    let got = checkbox("Pick", &items).await;
    println!("GOT {got:?}");
}

fn command() -> tokio::process::Command {
    let mut env = Env::from_process();
    env.insert(CHILD.into(), "1".into());
    let program = std::env::current_exe().expect("this program");
    let mut command: tokio::process::Command = exec::command(program.to_str().expect("a path"), &env).into();
    command.args(["child", "--exact", "--nocapture"]).kill_on_drop(true);
    command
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
        let mut child = command.spawn().expect("the child");
        let mut stdin = child.stdin.take().expect("a pipe");
        stdin.write_all(input.as_bytes()).await.expect("written");
        drop(stdin);
        let done = child.wait_with_output().await.expect("the end");
        assert_eq!(got(&done.stdout), expected, "{input:?}");
        assert!(String::from_utf8_lossy(&done.stderr).contains("  2) beta\n"));
    }
}

// The two ends of a new terminal of 80 columns.
fn terminal() -> (std::fs::File, OwnedFd) {
    let (mut own, mut other) = (0, 0);
    let mut size = libc::winsize {
        ws_row: 24,
        ws_col: 80,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let name = std::ptr::null_mut();
    let modes = std::ptr::null_mut();
    // SAFETY: openpty writes the two descriptors, and takes null for a name and modes.
    let failed = unsafe { libc::openpty(&raw mut own, &raw mut other, name, modes, &raw mut size) };
    assert_eq!(failed, 0, "a terminal");
    // SAFETY: both are new descriptors that nothing else owns.
    unsafe { (std::fs::File::from_raw_fd(own), OwnedFd::from_raw_fd(other)) }
}

fn echoes(terminal: &OwnedFd) -> bool {
    // SAFETY: termios is a plain C struct; all zeros is a value of it.
    let mut modes: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: tcgetattr writes into the struct that the pointer names.
    assert_eq!(unsafe { libc::tcgetattr(terminal.as_raw_fd(), &raw mut modes) }, 0);
    modes.c_lflag & libc::ECHO != 0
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
        let (mut screen, other) = terminal();
        let mut command = command();
        let end = || Stdio::from(other.try_clone().expect("the terminal"));
        command.stdin(end()).stderr(end()).stdout(Stdio::piped());
        let mut child = command.spawn().expect("the child");
        let pid = i32::try_from(child.id().expect("a pid")).expect("a pid");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut reader = screen.try_clone().expect("the terminal");
        let into = seen.clone();
        std::thread::spawn(move || {
            let mut piece = [0; 1024];
            while let Ok(length @ 1..) = reader.read(&mut piece) {
                into.lock().expect("the screen").extend_from_slice(&piece[..length]);
            }
        });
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
