//! The folders of the recordings have one path on a machine, as the recorded answers name it: one run at a time there.

use std::fs::File;
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

// Far longer than the tests of one program take in such a folder.
const LONGEST: Duration = Duration::from_secs(300);

/// Waits for every other test program in `folder`, also one of another user. The lock lasts as long as the file.
pub fn only_one_in(folder: &str) -> File {
    // Beside the folder, so that a run that has a /tmp of its own (mac-tmp.sh) finds it too.
    let lock = format!("{folder}.lock");
    let file = File::options()
        .read(true)
        .append(true)
        .create(true)
        .open(&lock)
        // Another user made it: it can be locked when it can be read.
        .or_else(|_| File::open(&lock))
        .expect("the lock file");
    let began = Instant::now();
    // SAFETY: flock takes a number and a flag; the descriptor is open.
    while unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        assert!(
            began.elapsed() < LONGEST,
            "another test program has held {lock} for {LONGEST:?}: does it hang?"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    file
}
