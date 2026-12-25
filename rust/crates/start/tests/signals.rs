//! The signals of the process (`ksp_start::signals`). One test binary, one test: signals are one for the process.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::os::unix::process::ExitStatusExt;
use std::time::Duration;

use ksp_base::{Env, started};
use ksp_start::signals::{ProcessSignals, Signal};
use tokio::sync::broadcast::Receiver;

const CHILD: &str = "KSP_START_TEST_SIGNALS";

fn raise(signal: libc::c_int) {
    // SAFETY: raise only sends a signal to this thread.
    assert_eq!(unsafe { libc::raise(signal) }, 0);
}

async fn next(from: &mut Receiver<Signal>) -> Signal {
    tokio::time::timeout(Duration::from_secs(60), from.recv())
        .await
        .expect("a signal")
        .expect("open")
}

// The test stands for a shell that starts ksproxy: it hands its own environment over.
#[allow(clippy::disallowed_methods)]
#[test]
fn signals_come_as_one_stream_and_the_claim_is_given_back() {
    if std::env::var_os(CHILD).is_some() {
        return child();
    }
    let dir = std::env::temp_dir().join(format!("ksp-start-signals-{}", tmp_names::tag()));
    let status = std::process::Command::new(std::env::current_exe().expect("the program"))
        .args([
            "signals_come_as_one_stream_and_the_claim_is_given_back",
            "--exact",
            "--nocapture",
        ])
        .env(CHILD, &dir)
        .stdout(std::process::Stdio::piped())
        .output()
        .expect("the child");
    let said = String::from_utf8_lossy(&status.stdout).into_owned();
    std::fs::remove_dir_all(&dir).ok();
    assert!(said.contains("claimed: it lives"), "{said}");
    assert!(!said.contains("not ended"), "{said}");
    assert_eq!(status.status.signal(), Some(libc::SIGTERM), "{said}");
}

// Stands for a ksproxy: with the list of the started programs, which ends the process at a stop signal that nobody
// claims.
fn child() {
    let dir = std::env::var(CHILD).expect("the folder");
    let env = Env::from_iter([("HOME".to_owned(), dir.clone()), ("XDG_STATE_HOME".to_owned(), dir)]);
    let _list = started::open_list(&env).expect("the list");
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    runtime.block_on(async {
        let signals = ProcessSignals::listen().expect("listen");
        let other = signals.clone();
        let mut heard = signals.subscribe();

        signals.send(Signal::Resize);
        assert_eq!(next(&mut heard).await, Signal::Resize);
        (signals.interrupt())();
        assert_eq!(next(&mut heard).await, Signal::Interrupt);
        for (number, signal) in [
            (libc::SIGINT, Signal::Interrupt),
            (libc::SIGTERM, Signal::Terminate),
            (libc::SIGHUP, Signal::HangUp),
            (libc::SIGWINCH, Signal::Resize),
            (libc::SIGCONT, Signal::Continue),
        ] {
            raise(number);
            assert_eq!(next(&mut heard).await, signal);
        }

        // One clone is left: the claim is still held.
        drop(signals);
        raise(libc::SIGTERM);
        assert_eq!(next(&mut heard).await, Signal::Terminate);
        println!("claimed: it lives");

        drop(other);
        raise(libc::SIGTERM);
        tokio::time::sleep(Duration::from_secs(60)).await;
        println!("not ended");
    });
}
