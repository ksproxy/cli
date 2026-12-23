//! A trial: does one SIGKILL to a group reach a child that is just being forked, and does a repeat help?
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

const SCRIPT: &str = "echo; f() { ( if [ $1 -gt 0 ]; then f $(($1-1)); else cat; fi; : ); }; f 6; :";

fn kill(group: i32, signal: i32) -> i32 {
    if unsafe { libc::kill(-group, signal) } == 0 { 0 } else { io::Error::last_os_error().raw_os_error().unwrap() }
}

fn pause(step: u64) {
    let until = Instant::now() + Duration::from_micros(step);
    while Instant::now() < until {
        std::hint::spin_loop();
    }
}

fn all_gone(child: &Child, limit: i32) -> bool {
    let mut poll = libc::pollfd { fd: child.stdout.as_ref().unwrap().as_raw_fd(), events: libc::POLLIN, revents: 0 };
    unsafe { libc::poll(&mut poll, 1, limit) == 1 }
}

/// How many of the groups had a program left, by the moment of the signal (in steps of 1 ms after `from`).
fn round(name: &str, first_line: bool, from: u64, range: u64, tries: u64) {
    let mut left: BTreeMap<u64, u32> = BTreeMap::new();
    let mut started = Duration::ZERO;
    for n in 0..tries {
        let begun = Instant::now();
        let mut sh = ksp_base::exec::command("/bin/sh", &ksp_base::Env::new());
        sh.args(["-c", SCRIPT]).process_group(0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child: Child = sh.spawn().unwrap();
        let group = i32::try_from(child.id()).unwrap();
        // Always read, so that a line is no sign of life later; before the pause only when it is asked for.
        if first_line {
            child.stdout.as_mut().unwrap().read_exact(&mut [0]).unwrap();
            started += begun.elapsed();
        }
        let at = from + (n * 7_919) % range;
        pause(at);
        kill(group, libc::SIGKILL);
        let out = child.stdout.take();
        let input = child.stdin.take();
        child.wait().unwrap();
        child.stdout = out;
        if !first_line {
            // The line, when it was printed.
            while all_gone(&child, 0) && matches!(child.stdout.as_mut().unwrap().read(&mut [0; 16]), Ok(1..)) {}
        }
        if !all_gone(&child, 200) {
            *left.entry(at / 1000).or_default() += 1;
            for _ in 0..20 {
                kill(group, libc::SIGKILL);
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        drop(input);
    }
    let sum: u32 = left.values().sum();
    println!("RACE {name}: {sum} of {tries} left; by ms {left:?}; until the line {:?} each", started / tries as u32);
}

#[test]
fn moments() {
    for _ in 0..2 {
        round("no line, 0.5 to 25 ms", false, 500, 25_000, 1000);
        round("after the line, 0 to 3 ms", true, 0, 3_000, 200);
        round("after the line, 0 to 10 ms", true, 0, 10_000, 200);
        round("after the line, 0 to 20 ms", true, 0, 20_000, 200);
    }
}
