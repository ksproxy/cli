//! A trial: does one SIGKILL to a group reach a child that is just being forked, and does a repeat help?
use std::collections::BTreeMap;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const SCRIPT: &str = "f() { ( if [ $1 -gt 0 ]; then f $(($1-1)); else cat; fi; : ); }; f 6; :";

fn start() -> Child {
    let mut sh = Command::new("/bin/sh");
    sh.args(["-c", SCRIPT]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    unsafe {
        sh.pre_exec(|| if libc::setsid() == -1 { Err(io::Error::last_os_error()) } else { Ok(()) });
    }
    sh.spawn().unwrap()
}

fn kill(group: i32, signal: i32) -> i32 {
    if unsafe { libc::kill(-group, signal) } == 0 { 0 } else { io::Error::last_os_error().raw_os_error().unwrap() }
}

fn pause(step: u64) {
    let until = Instant::now() + Duration::from_micros(step);
    while Instant::now() < until {
        std::hint::spin_loop();
    }
}

// Whether everything that holds the other end is gone within the time.
fn all_gone(child: &Child, limit: i32) -> bool {
    let mut poll = libc::pollfd { fd: child.stdout.as_ref().unwrap().as_raw_fd(), events: libc::POLLIN, revents: 0 };
    unsafe { libc::poll(&mut poll, 1, limit) == 1 }
}

fn round(repeat: bool, tries: u64) {
    let (mut left, mut more, mut most) = (0, 0, 0);
    let mut answers: BTreeMap<String, u32> = BTreeMap::new();
    for n in 0..tries {
        let mut child = start();
        let group = i32::try_from(child.id()).unwrap();
        pause(500 + (n * 37) % 12_000);
        kill(group, libc::SIGKILL);
        if n % 8 == 0 {
            std::thread::sleep(Duration::from_millis(20));
            *answers.entry(format!("leader dead, not reaped: {}", kill(group, 0))).or_default() += 1;
        }
        let out = child.stdout.take();
        let input = child.stdin.take();
        child.wait().unwrap();
        child.stdout = out;
        if repeat {
            let mut rounds = 0;
            while !all_gone(&child, 1) && rounds < 100 {
                rounds += 1;
                kill(group, libc::SIGKILL);
            }
            more += u32::from(rounds > 0);
            most = most.max(rounds);
        }
        if !all_gone(&child, 200) {
            left += 1;
            for _ in 0..20 {
                kill(group, libc::SIGKILL);
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        *answers.entry(format!("all gone: {}", kill(group, 0))).or_default() += 1;
        drop(input);
    }
    println!("RACE repeat={repeat}: {left} of {tries} groups had a program left; {more} needed another kill, at most {most}; {answers:?}");
}

#[test]
fn one_kill_and_a_repeat() {
    for _ in 0..2 {
        round(false, 1000);
        round(true, 1000);
    }
}
