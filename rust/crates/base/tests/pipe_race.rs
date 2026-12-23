// A trial, not for the program: can a program inherit a pipe that another thread is just making?
// Four threads make and close pipes without a pause, as the start of a program does; four more start `ls /dev/fd`.
// A program must see 0, 1, 2 and the one that ls opens itself: more is a pipe of another thread.
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static ONE: Mutex<()> = Mutex::new(());

fn trial(name: &str, makers: usize, fork: bool, locked: bool) {
    let (over, seen_all) = (AtomicBool::new(false), Mutex::new(std::collections::BTreeMap::<usize, usize>::new()));
    std::thread::scope(|s| {
        for _ in 0..makers {
            s.spawn(|| {
                while !over.load(Ordering::Relaxed) {
                    let _turn = locked.then(|| ONE.lock().unwrap());
                    drop(std::io::pipe().unwrap());
                }
            });
        }
        let all: Vec<_> = (0..4)
            .map(|_| {
                s.spawn(|| {
                    for _ in 0..200 {
                        let mut command = Command::new("/bin/ls");
                        command.arg("/dev/fd").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
                        if fork {
                            unsafe {
                                command.pre_exec(|| {
                                    libc::setsid();
                                    Ok(())
                                });
                            }
                        }
                        let turn = locked.then(|| ONE.lock().unwrap());
                        let child = command.spawn().unwrap();
                        drop(turn);
                        let seen = child.wait_with_output().unwrap().stdout;
                        let lines = String::from_utf8_lossy(&seen).lines().count();
                        *seen_all.lock().unwrap().entry(lines).or_default() += 1;
                    }
                })
            })
            .collect();
        all.into_iter().for_each(|one| one.join().unwrap());
        over.store(true, Ordering::Relaxed);
    });
    println!("PIPES {name}: open files of a program, and how many had so many: {:?}", seen_all.into_inner().unwrap());
}

#[test]
fn a_program_that_starts_while_a_pipe_is_made() {
    trial("no other thread", 0, false, false);
    trial("no other thread, own session", 0, true, false);
    trial("as std starts it", 4, false, false);
    trial("own session", 4, true, false);
    trial("one after the other", 4, false, true);
    trial("one after the other, own session", 4, true, true);
}
