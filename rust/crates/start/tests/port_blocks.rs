//! The lock files of the port blocks stay in `/tmp`, for the next run, which may be that of another user.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

#[path = "support/ports.rs"]
mod ports;

use std::fs::{File, Permissions};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

#[test]
fn a_block_whose_file_cannot_be_written_is_claimed_all_the_same() {
    let path = format!("/tmp/ksp-test-ports-block-{}", tmp_names::tag());
    let _ = std::fs::remove_file(&path);
    // As a run of another user leaves it: this one may read it and no more.
    File::create(&path).unwrap();
    std::fs::set_permissions(&path, Permissions::from_mode(0o444)).unwrap();
    let held = ports::lock_block(&path);
    assert!(held.is_some(), "{path}");
    assert!(ports::lock_block(&path).is_none(), "held by the one before");
    drop(held);
    std::fs::remove_file(&path).unwrap();
    // One that is made can be read by all.
    drop(ports::lock_block(&path).expect("a new file"));
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o444, 0o444);
    std::fs::remove_file(&path).unwrap();
}

// A child that is forked while a port is looked at holds the looking socket until it becomes its program.
// Only `true` is started, which needs no chosen environment.
#[allow(clippy::disallowed_methods)]
#[test]
fn a_port_can_be_listened_at_at_once_while_other_threads_start_children() {
    let done = AtomicBool::new(false);
    let refused = std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    let mut child = Command::new("true");
                    // As the product does before some of its programs: a fork, not a `posix_spawn`.
                    // SAFETY: the closure does nothing.
                    unsafe { child.pre_exec(|| Ok(())) };
                    child.status().expect("true");
                }
            });
        }
        let refused = (0..2000).filter(|_| TcpListener::bind(("127.0.0.1", ports::free_port())).is_err());
        let refused = refused.count();
        done.store(true, Ordering::Relaxed);
        refused
    });
    assert_eq!(refused, 0);
}
