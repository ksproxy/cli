//! Programs started beside each other, in a process of its own: a child holds the pipes of the others until it runs its
//! own file.

use ksp_base::{Env, exec, started};
use std::os::unix::process::CommandExt;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

// A program that takes long from its fork to its own file, as a new or large one can on a Mac.
fn slow_start(env: &Env) {
    let mut command = exec::command("true", env);
    command.stdout(Stdio::null());
    // SAFETY: the closure runs in the child between fork and exec, where usleep is a system call alone.
    unsafe {
        command.pre_exec(|| {
            libc::usleep(700_000);
            Ok(())
        });
    }
    started::spawn_alone(|| command.spawn()).unwrap().wait().unwrap();
}

#[test]
fn a_neighbour_that_is_slow_to_start_cuts_no_output() {
    let env = Env::from([("PATH".into(), "/usr/bin:/bin".into())]);
    let over = AtomicBool::new(false);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    std::thread::scope(|threads| {
        for _ in 0..4 {
            threads.spawn(|| {
                while !over.load(Ordering::Relaxed) {
                    slow_start(&env);
                    std::thread::sleep(Duration::from_millis(50));
                }
            });
        }
        let begun = Instant::now();
        let (mut runs, mut cut) = (0, 0);
        while begun.elapsed() < Duration::from_secs(10) {
            let ran = runtime.block_on(exec::run("printf", &["x"], exec::Options::new(&env)));
            runs += 1;
            cut += u32::from(ran.cut_off);
        }
        over.store(true, Ordering::Relaxed);
        assert_eq!(cut, 0, "of {runs} runs");
    });
}
