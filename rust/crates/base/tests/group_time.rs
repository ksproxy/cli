//! A trial: how long the end of a group takes.
use ksp_base::session::{end_group, kill_again, signal_group};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

fn start(script: &str) -> (Child, i32) {
    let mut sh = ksp_base::exec::command("/bin/sh", &ksp_base::Env::new());
    sh.args(["-c", script]).process_group(0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = sh.spawn().unwrap();
    child.stdout.as_mut().unwrap().read_exact(&mut [0]).unwrap();
    let group = i32::try_from(child.id()).unwrap();
    (child, group)
}

fn tell(name: &str, mut times: Vec<Duration>) {
    times.sort();
    let at = |part: usize| times[(times.len() - 1) * part / 100];
    println!("TIME {name}: middle {:?}, 90% {:?}, 99% {:?}, longest {:?} of {}", at(50), at(90), at(99), at(100), times.len());
}

#[test]
fn how_long() {
    let quiet = "echo; cat; :";
    let forking = "echo; f() { ( if [ $1 -gt 0 ]; then f $(($1-1)); else cat; fi; : ); }; f 6; :";
    for (name, script, pause) in [("one child", quiet, 20), ("forking", forking, 0)] {
        let mut times = Vec::new();
        for _ in 0..200 {
            let (mut child, group) = start(script);
            std::thread::sleep(Duration::from_millis(pause));
            let begun = Instant::now();
            end_group(group).unwrap();
            times.push(begun.elapsed());
            child.wait().unwrap();
        }
        tell(name, times);
    }
    for once in [false, true] {
        let mut times = Vec::new();
        for _ in 0..15 {
            let mut all: Vec<_> = (0..16).map(|_| start(quiet)).collect();
            std::thread::sleep(Duration::from_millis(20));
            let begun = Instant::now();
            if once {
                let groups: Vec<i32> = all.iter().map(|one| one.1).collect();
                groups.iter().for_each(|&group| signal_group(group, libc::SIGKILL).unwrap());
                kill_again(&groups);
            } else {
                all.iter().for_each(|one| end_group(one.1).unwrap());
            }
            times.push(begun.elapsed());
            all.iter_mut().for_each(|one| drop(one.0.wait()));
        }
        tell(if once { "16 in one call" } else { "16 one after the other" }, times);
    }
}
