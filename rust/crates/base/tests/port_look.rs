//! A look at a port beside programs that are started, in a process of its own: here nothing starts a program or opens a
//! port but what stands below.

use ksp_base::{Env, exec, started};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[path = "../../start/tests/support/ports.rs"]
mod ports;

#[test]
fn a_free_port_stays_free_while_programs_start() {
    // A port that no other test of this machine gets: the look below is for one that nothing holds.
    let port = ports::free_port();
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    assert!(started::port_is_held(port));
    drop(listener);
    let env = Env::from([("PATH".into(), "/usr/bin:/bin".into())]);
    let over = AtomicBool::new(false);
    std::thread::scope(|threads| {
        for _ in 0..4 {
            threads.spawn(|| {
                while !over.load(Ordering::Relaxed) {
                    exec::run_sync("true", &[], &env, Duration::from_secs(5)).unwrap();
                }
            });
        }
        // `run` starts its programs under `Starting`, `run_sync` does not.
        threads.spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            while !over.load(Ordering::Relaxed) {
                let ran = runtime.block_on(exec::run("true", &[], exec::Options::new(&env)));
                assert_eq!(ran.exit_code, Some(0));
            }
        });
        let begun = Instant::now();
        let (mut looks, mut held) = (0, 0);
        while begun.elapsed() < Duration::from_secs(3) {
            looks += 1;
            held += u32::from(started::port_is_held(port));
        }
        over.store(true, Ordering::Relaxed);
        assert_eq!(held, 0, "of {looks} looks");
    });
}
