// Starting programs with many descriptors open and under load. A test binary of its own: it raises a limit of the
// process and fills its table of descriptors.
mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::{Env, exec};
use std::net::ToSocketAddrs;
use std::os::fd::AsRawFd;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

// The tests change and count what is open in this process, so one runs at a time.
static TURN: Mutex<()> = Mutex::new(());

fn turn() -> std::sync::MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[test]
fn a_program_gets_none_of_thousands_of_descriptors() {
    let _turn = turn();
    let (from, _to) = std::io::pipe().unwrap();
    // 3,000, or as many as the limit of this run has room for beside what is open already.
    // SAFETY: getrlimit writes one rlimit, and setrlimit reads it.
    let count = unsafe {
        let mut limit: libc::rlimit = std::mem::zeroed();
        assert_eq!(libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit), 0);
        if limit.rlim_cur < 4096 {
            limit.rlim_cur = limit.rlim_max.min(4096);
            assert_eq!(libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limit), 0);
        }
        i32::try_from(limit.rlim_cur.saturating_sub(100).min(3000)).unwrap()
    };
    // SAFETY: F_DUPFD and F_DUPFD_CLOEXEC make a descriptor of an open one.
    let copy = |how: libc::c_int| unsafe { libc::fcntl(from.as_raw_fd(), how, 3) };
    let mut many: Vec<i32> = (0..count).map(|_| copy(libc::F_DUPFD_CLOEXEC)).collect();
    // The last one, above all of them, without the mark.
    let top = copy(libc::F_DUPFD);
    many.push(top);
    let started = exec::command("/bin/ls", &Env::new())
        .arg("/dev/fd")
        .stdin(Stdio::null())
        .output();
    for descriptor in &many {
        // SAFETY: made above, and nothing else holds it.
        unsafe { libc::close(*descriptor) };
    }
    assert!(many.iter().all(|&descriptor| descriptor >= 0) && top > count, "{top}");
    let seen = String::from_utf8_lossy(&started.unwrap().stdout).into_owned();
    // Without the marks of `keep_inherited_from_programs` Linux hands the unmarked one over, as Node does there.
    if cfg!(target_os = "macos") {
        assert!(!seen.lines().any(|line| line == top.to_string()), "{seen}");
    }
}

#[test]
fn a_program_that_cannot_start_says_why() {
    let _turn = turn();
    let file = std::env::temp_dir().join(format!("ksp-no-x-{}", tmp_names::tag()));
    std::fs::write(&file, "#!/bin/sh\n").unwrap();
    let no_x = file.to_str().unwrap().to_owned();
    let env = Env::new();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    for (program, code) in [("/nowhere/program", "ENOENT"), (no_x.as_str(), "EACCES")] {
        let ran = runtime.block_on(exec::run(program, &[], exec::Options::new(&env)));
        assert_eq!(ran.spawn_error, Some(format!("spawn {program} {code}")));
    }
    std::fs::remove_file(&file).unwrap();
}

#[test]
#[ignore = "10,000 starts under load: run by hand, on a Mac"]
fn ten_thousand_starts_under_load_each_end_in_time() {
    let _turn = turn();
    let over = AtomicBool::new(false);
    let going = || !over.load(Ordering::Relaxed);
    let longest = std::thread::scope(|threads| {
        for _ in 0..4 {
            threads.spawn(|| {
                while going() {
                    drop(std::io::pipe().unwrap());
                }
            });
        }
        for _ in 0..2 {
            threads.spawn(|| {
                while going() {
                    drop(("localhost", 80).to_socket_addrs().map(Iterator::count));
                }
            });
            threads.spawn(|| {
                while going() {
                    let many: Vec<Vec<u8>> = (0..1000).map(|size| vec![1; 100 + size * 37]).collect();
                    std::hint::black_box(&many);
                }
            });
        }
        let starts: Vec<_> = (0..8)
            .map(|_| {
                threads.spawn(|| {
                    let env = Env::new();
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .unwrap();
                    let mut longest = Duration::ZERO;
                    for _ in 0..1250 {
                        let started = Instant::now();
                        let ran = runtime.block_on(exec::run("/usr/bin/true", &[], exec::Options::new(&env)));
                        longest = longest.max(started.elapsed());
                        assert_eq!((ran.exit_code, ran.spawn_error), (Some(0), None));
                    }
                    longest
                })
            })
            .collect();
        let longest: Vec<_> = starts.into_iter().map(std::thread::ScopedJoinHandle::join).collect();
        over.store(true, Ordering::Relaxed);
        longest.into_iter().map(Result::unwrap).max().unwrap_or_default()
    });
    println!("the longest of 10,000 starts took {longest:?}");
    assert!(longest <= Duration::from_secs(5), "{longest:?}");
}
