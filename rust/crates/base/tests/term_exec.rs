//! A trial: what a SIGTERM does to a shell that is just replacing itself by another program.
use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::process::ExitStatusExt;
use std::process::Stdio;
use std::time::{Duration, Instant};

#[test]
fn a_signal_in_the_exec() {
    for script in ["echo; exec cat", "echo; read line"] {
        let mut ends: BTreeMap<String, u32> = BTreeMap::new();
        for n in 0..1500u64 {
            let mut sh = ksp_base::exec::command("/bin/sh", &ksp_base::Env::new());
            sh.args(["-c", script]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
            let mut child = sh.spawn().unwrap();
            child.stdout.as_mut().unwrap().read_exact(&mut [0]).unwrap();
            let until = Instant::now() + Duration::from_micros((n * 7919) % 3000);
            while Instant::now() < until {
                std::hint::spin_loop();
            }
            unsafe { libc::kill(i32::try_from(child.id()).unwrap(), libc::SIGTERM) };
            let input = child.stdin.take();
            let status = child.wait().unwrap();
            drop(input);
            *ends.entry(format!("signal {:?} code {:?}", status.signal(), status.code())).or_default() += 1;
        }
        println!("TERM {script}: {ends:?}");
    }
}
