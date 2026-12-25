//! The lock files of the port blocks stay in `/tmp`, for the next run, which may be that of another user.

#[path = "support/ports.rs"]
mod ports;

use std::fs::{File, Permissions};
use std::os::unix::fs::PermissionsExt;

#[test]
fn a_block_whose_file_cannot_be_written_is_claimed_all_the_same() {
    let path = format!("/tmp/ksp-test-ports-block-{}", std::process::id());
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
