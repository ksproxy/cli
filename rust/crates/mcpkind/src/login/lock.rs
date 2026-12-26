//! `withLoginLock`: one renewal at a time, also between two processes, by a file next to the item.

use crate::client::STOPPED;
use ksp_base::session::pid_gone;
use ksp_base::time;
use ksp_base::traits::{Stop, stopped};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, SystemTime};
use tokio::time::Instant;

use super::{LOCK_NOT_TAKEN, RENEWAL_FAILED};

const POLL: Duration = Duration::from_millis(100);
/// The most of a lock file that is read: its pid and time take about 40 bytes.
const READ_BYTES: u64 = 256;

pub struct LockOptions {
    /// How long a lock of another is waited for.
    pub wait: Duration,
    /// A lock so old is taken over.
    pub stale: Duration,
    pub stop: Option<Stop>,
}

/// Why the work did not run. `gone`: the folder of the lock is not there, so the item is gone with it.
#[derive(Debug)]
pub struct LockFailed {
    pub error: &'static str,
    pub gone: bool,
}

/// What the lock file holds: its text and its time of change.
#[derive(PartialEq)]
struct Seen {
    text: Vec<u8>,
    changed: SystemTime,
}

/// What the lock file holds now, from one open file; None when it is gone, is not a regular file (a folder or a named
/// pipe is never read), or cannot be read. Opened without waiting, so that a named pipe never holds the process.
fn read_lock(path: &str) -> Option<Seen> {
    let file = std::fs::File::options()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let found = file.metadata().ok().filter(std::fs::Metadata::is_file)?;
    let mut text = Vec::new();
    file.take(READ_BYTES).read_to_end(&mut text).ok()?;
    Some(Seen {
        text,
        changed: found.modified().ok()?,
    })
}

/// `^([1-9][0-9]{0,9}) `: the pid a lock names.
fn pid_of(text: &[u8]) -> Option<u64> {
    let space = text.iter().position(|b| *b == b' ')?;
    let digits = &text[..space];
    let shaped = (1..=10).contains(&digits.len()) && digits.iter().all(u8::is_ascii_digit) && digits[0] != b'0';
    shaped.then(|| std::str::from_utf8(digits).ok()?.parse().ok())?
}

/// Whether the process of the lock is gone, or the lock is older than `stale`.
fn is_stale(held: &Seen, stale: Duration) -> bool {
    // A number that no process can have is one that is gone.
    let gone = pid_of(&held.text).is_some_and(|pid| i32::try_from(pid).map_or(true, pid_gone));
    gone || held.changed.elapsed().is_ok_and(|age| age > stale)
}

/// Removes a stale lock when it is still the one that was seen. A risk is left, as in Node: another process may take
/// over the same stale lock between this read and the removal, so that two renewals may overlap once. True when the
/// lock that was seen is gone; false when another is there now, or none can be read; an error when it cannot be
/// removed.
fn remove_same(path: &str, seen: &Seen) -> std::io::Result<bool> {
    if read_lock(path).is_none_or(|again| again != *seen) {
        return Ok(false);
    }
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(true),
    }
}

/// Whether the lock is still this process's.
#[derive(Clone)]
pub struct Held {
    path: String,
    own: String,
}

impl Held {
    pub fn held(&self) -> bool {
        read_lock(&self.path).is_some_and(|seen| seen.text == self.own.as_bytes())
    }
}

/// The lock while it is this process's: removed when it is dropped, also when the work is given up.
struct Guard(Held);

impl Drop for Guard {
    fn drop(&mut self) {
        // One that cannot be read is left to become stale.
        if self.0.held() {
            std::fs::remove_file(&self.0.path).ok();
        }
    }
}

fn make(path: &str, own: &str) -> std::io::Result<()> {
    let mut file = std::fs::File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(own.as_bytes())
}

/// Runs `work` while this process holds the lock file `path`, made new with mode 0600 and holding the pid and the time.
/// A lock that cannot be read is waited for; one whose process is gone or that is too old is taken over.
pub async fn with_login_lock<T, F, Fut>(path: &str, options: &LockOptions, work: F) -> Result<T, LockFailed>
where
    F: FnOnce(Held) -> Fut,
    Fut: Future<Output = T>,
{
    let refused = |error, gone| LockFailed { error, gone };
    let own = format!("{} {}\n", std::process::id(), time::iso_string(time::now_ms()));
    let started = Instant::now();
    loop {
        if options.stop.as_ref().is_some_and(|stop| *stop.borrow()) {
            return Err(refused(STOPPED, false));
        }
        match make(path, &own) {
            Ok(()) => break,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(refused(LOCK_NOT_TAKEN, true)),
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
                return Err(refused(LOCK_NOT_TAKEN, false));
            }
            Err(_) => {}
        }
        if let Some(held) = read_lock(path).filter(|held| is_stale(held, options.stale)) {
            // A lock that cannot be removed ends the wait, as the error that Node throws does.
            let removed = remove_same(path, &held).map_err(|_| refused(RENEWAL_FAILED, false))?;
            if removed {
                tokio::task::yield_now().await;
                continue;
            }
        }
        let left = options.wait.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Err(refused(LOCK_NOT_TAKEN, false));
        }
        let pause = tokio::time::sleep(POLL.min(left));
        match options.stop.clone() {
            Some(stop) => tokio::select! { () = pause => {}, () = stopped(stop) => {} },
            None => pause.await,
        }
    }
    let held = Held {
        path: path.to_owned(),
        own,
    };
    let _guard = Guard(held.clone());
    Ok(work(held).await)
}

#[cfg(test)]
mod tests {
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

    use super::*;

    #[test]
    fn a_stale_lock_that_changed_since_it_was_seen_is_not_removed() {
        let path = std::env::temp_dir().join(format!("ksp-lock-{}", tmp_names::tag()));
        let path = path.to_string_lossy().into_owned();
        std::fs::write(&path, "2147483646 then\n").unwrap();
        let seen = read_lock(&path).unwrap();
        assert!(is_stale(&seen, Duration::from_secs(120)));
        std::fs::write(&path, "1 the lock of another process\n").unwrap();
        assert!(!remove_same(&path, &seen).unwrap());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "1 the lock of another process\n"
        );
        assert!(remove_same(&path, &read_lock(&path).unwrap()).unwrap());
        assert!(!std::path::Path::new(&path).exists());
    }

    #[test]
    fn the_pid_of_a_lock_is_up_to_ten_digits_before_a_space() {
        assert_eq!(pid_of(b"12 now"), Some(12));
        assert_eq!(pid_of(b"9999999999 now"), Some(9_999_999_999));
        for text in [
            &b"012 now"[..],
            b"0 now",
            b"12",
            b"-1 now",
            b"12345678901 now",
            b"",
            b" 1",
            b"1\n",
        ] {
            assert_eq!(pid_of(text), None, "{text:?}");
        }
    }

    /// The path of a stale lock that cannot be removed: in a folder that nobody may write; for root, which may write
    /// there all the same, a file of Linux that no one can remove.
    fn kept_lock() -> (String, Option<std::path::PathBuf>) {
        use std::os::unix::fs::PermissionsExt;
        // SAFETY: getuid only reads the user id of this process.
        if unsafe { libc::getuid() } == 0 {
            return ("/proc/sys/kernel/ostype".to_owned(), None);
        }
        let folder = std::env::temp_dir().join(format!("ksp-lock-kept-{}", tmp_names::tag()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("item.lock").to_string_lossy().into_owned();
        std::fs::write(&path, "2147483646 then\n").unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        (path, Some(folder))
    }

    #[tokio::test]
    async fn a_stale_lock_that_cannot_be_removed_fails_the_work_and_never_spins() {
        use std::os::unix::fs::PermissionsExt;
        let (path, folder) = kept_lock();
        let options = LockOptions {
            wait: Duration::from_secs(1),
            stale: Duration::ZERO,
            stop: None,
        };
        let done = tokio::time::timeout(
            Duration::from_secs(5),
            with_login_lock(&path, &options, |_| async { panic!("the work ran") }),
        )
        .await;
        if let Some(folder) = folder {
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::remove_dir_all(folder).unwrap();
        }
        let failed: Result<(), LockFailed> = done.expect("the lock is waited for without end");
        let failed = failed.expect_err("not taken");
        assert_eq!((failed.error, failed.gone), ("the renewal failed", false));
    }

    #[test]
    fn only_the_start_of_a_lock_file_is_read() {
        let path = std::env::temp_dir().join(format!("ksp-lock-long-{}", tmp_names::tag()));
        let path = path.to_string_lossy().into_owned();
        std::fs::write(&path, "1 ".repeat(1000)).unwrap();
        assert_eq!(read_lock(&path).unwrap().text.len(), 256);
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn a_lock_that_cannot_be_made_for_another_reason_is_not_waited_for() {
        let file = std::env::temp_dir().join(format!("ksp-lock-file-{}", tmp_names::tag()));
        std::fs::write(&file, "").unwrap();
        let path = format!("{}/item.lock", file.to_string_lossy());
        let options = LockOptions {
            wait: Duration::from_secs(20),
            stale: Duration::from_secs(120),
            stop: None,
        };
        let started = std::time::Instant::now();
        let done: Result<(), LockFailed> = with_login_lock(&path, &options, |_| async {}).await;
        let failed = done.expect_err("not taken");
        assert_eq!((failed.error, failed.gone), (LOCK_NOT_TAKEN, false));
        assert!(started.elapsed() < Duration::from_secs(5));
        std::fs::remove_file(file).unwrap();
    }
}
