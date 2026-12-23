//! A trial: what a SIGTERM does to a shell that is just replacing itself by a large program, with others beside it.
#[path = "common/mod.rs"]
#[allow(dead_code, unused_imports)]
mod common;
use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::process::ExitStatusExt;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[test]
fn stays() {
    if std::env::var_os("KSP_TRIAL_STAYS").is_some() {
        std::thread::sleep(Duration::from_secs(20));
    }
}

#[test]
fn a_signal_in_the_exec() {
    if std::env::var_os("KSP_TRIAL_STAYS").is_some() {
        return;
    }
    let me = std::env::current_exe().unwrap();
    println!("TERM the program has {} bytes", std::fs::metadata(&me).unwrap().len());
    for threads in [1u64, 8] {
        let ends: Mutex<BTreeMap<String, u32>> = Mutex::default();
        let when: Mutex<BTreeMap<u64, u32>> = Mutex::default();
        std::thread::scope(|scope| {
            for t in 0..threads {
                let (me, ends, when) = (&me, &ends, &when);
                scope.spawn(move || {
                    for n in 0..2000 / threads {
                        let mut env = ksp_base::Env::new();
                        env.insert("P".into(), me.to_string_lossy().into_owned());
                        env.insert("KSP_TRIAL_STAYS".into(), "1".into());
                        let mut sh = ksp_base::exec::command("/bin/sh", &env);
                        sh.args(["-c", "echo; exec 3>&1 >/dev/null; exec \"$P\" --exact stays --nocapture"]);
                        sh.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
                        let mut child = sh.spawn().unwrap();
                        child.stdout.as_mut().unwrap().read_exact(&mut [0]).unwrap();
                        let at = ((n * threads + t) * 7919) % 8000;
                        let until = Instant::now() + Duration::from_micros(at);
                        while Instant::now() < until {
                            std::hint::spin_loop();
                        }
                        unsafe { libc::kill(i32::try_from(child.id()).unwrap(), libc::SIGTERM) };
                        let input = child.stdin.take();
                        let status = child.wait().unwrap();
                        drop(input);
                        if status.signal() != Some(libc::SIGTERM) {
                            *when.lock().unwrap().entry(at / 500).or_default() += 1;
                        }
                        *ends.lock().unwrap().entry(format!("signal {:?} code {:?}", status.signal(), status.code())).or_default() += 1;
                    }
                });
            }
        });
        println!("TERM {threads} at once: {:?}; not SIGTERM by half ms {:?}", ends.lock().unwrap(), when.lock().unwrap());
    }
}
