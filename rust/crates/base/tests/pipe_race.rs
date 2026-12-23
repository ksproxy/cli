// A trial, not for the program: does a program that starts at the same moment keep the input of another one open?
// Six threads start `cat` with a pipe as its input and close it: each cat has to end at once. Six more start programs
// that stay. A cat that is still there after 1.5 s has its input held open by one of those.
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    Plain,
    Setsid,
    Locked,
    Marked,
}

static ONE: Mutex<()> = Mutex::new(());

fn start(how: How, program: &str, args: &[&str]) -> Child {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    if how == How::Setsid {
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    if how == How::Marked {
        unsafe {
            command.pre_exec(|| {
                for fd in 3..1024 {
                    let flags = libc::fcntl(fd, libc::F_GETFD);
                    if flags >= 0 {
                        libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
                    }
                }
                Ok(())
            });
        }
    }
    let _turn = (how == How::Locked).then(|| ONE.lock().unwrap());
    command.spawn().unwrap()
}

fn trial(how: How) -> (usize, usize, Duration) {
    let (stuck, count, over) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicBool::new(false));
    let stay = Arc::new(Mutex::new(Vec::new()));
    let begin = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                while !over.load(Ordering::Relaxed) {
                    let child = start(how, "/bin/sleep", &["30"]);
                    let mut all = stay.lock().unwrap();
                    all.push(child);
                    if all.len() > 60 {
                        let mut old: Child = all.remove(0);
                        drop(all);
                        old.kill().ok();
                        old.wait().ok();
                    }
                }
            });
        }
        let cats: Vec<_> = (0..6)
            .map(|_| {
                s.spawn(|| {
                    for _ in 0..250 {
                        let mut cat = start(how, "/bin/cat", &[]);
                        drop(cat.stdin.take());
                        count.fetch_add(1, Ordering::Relaxed);
                        let since = Instant::now();
                        while cat.try_wait().unwrap().is_none() {
                            if since.elapsed() > Duration::from_millis(1500) {
                                stuck.fetch_add(1, Ordering::Relaxed);
                                cat.kill().ok();
                                cat.wait().ok();
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(1));
                        }
                    }
                })
            })
            .collect();
        for cat in cats {
            cat.join().unwrap();
        }
        over.store(true, Ordering::Relaxed);
    });
    for child in stay.lock().unwrap().iter_mut() {
        child.kill().ok();
        child.wait().ok();
    }
    (stuck.into_inner(), count.into_inner(), begin.elapsed())
}

#[test]
fn programs_that_start_at_the_same_moment() {
    for how in [How::Plain, How::Setsid, How::Locked, How::Marked] {
        let (stuck, count, took) = trial(how);
        println!("PIPES {how:?}: {stuck} of {count} inputs held open, {:.1} s", took.as_secs_f64());
    }
}
