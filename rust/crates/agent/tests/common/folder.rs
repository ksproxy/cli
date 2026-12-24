//! The folders of the recordings have one path on a machine, as the recorded answers name it: one run at a time there.

use std::fs::File;
use std::os::fd::AsRawFd;

/// Waits for every other test program in `folder`, also one of another user. The lock lasts as long as the file.
pub fn only_one_in(folder: &str) -> File {
    let lock = format!("/tmp/ksp-test-folder{}", folder.replace('/', "-"));
    let file = File::options()
        .read(true)
        .append(true)
        .create(true)
        .open(&lock)
        // Another user made it: it can be locked when it can be read.
        .or_else(|_| File::open(&lock))
        .expect("the lock file");
    // SAFETY: flock takes a number and a flag; the descriptor is open.
    assert_eq!(unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) }, 0);
    file
}
