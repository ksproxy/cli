//! The follower of a log file that grows (src/log-follow.js): start shows each new line of its log, and the web page
//! of start --view reads the logs of every project with it. It reads in pieces of `READ_BYTES`, line by line, and gives
//! each entry with its place in the file. A file renamed by another process between two reads is not lost: its rest is
//! read from the rotated file of the same device and inode first, then the new file from its start. Only start gives
//! `max_bytes`, and so renames the file itself.

use ksp_base::audit::{rotate_audit, rotated_logs};
use ksp_base::{js, time};
use serde_json::Value;
use std::fs::{self, File};
use std::io::{self, BufRead};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// How often a log is looked at.
pub const FOLLOW_INTERVAL: Duration = Duration::from_millis(500);
/// A piece read at a time.
pub const READ_BYTES: usize = 64 * 1024;
/// A line longer than this is dropped whole: no audit entry comes near it.
pub const MAX_LINE_BYTES: usize = 1024 * 1024;
const RETIRE: Duration = Duration::from_millis(2000);

/// Where a line begins: the device and inode of its file, and the byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub dev: u64,
    pub ino: u64,
    pub offset: u64,
}

/// Where a follower starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum From {
    /// At this byte of the file that is now at the path.
    Offset(u64),
    /// In the file that was read up to there, which may have been renamed since.
    Place(Place),
}

// A place to read from: the file (None while not known), the byte after what was read, and the bytes of a line not yet
// ended.
struct Source {
    id: Option<(u64, u64)>,
    offset: u64,
    pending: Vec<u8>,
    // In a line that is too long: it is passed over up to its end.
    skipping: bool,
}

impl Source {
    fn new(id: Option<(u64, u64)>, offset: u64) -> Source {
        Source {
            id,
            offset,
            pending: Vec::new(),
            skipping: false,
        }
    }

    // Gives each whole line of `bytes`, read at the offset, with the byte where it begins. The end of the last line
    // waits in `pending` for the next piece; a line longer than `MAX_LINE_BYTES` is dropped whole.
    fn take_lines(&mut self, bytes: &[u8], on_line: &mut dyn FnMut(&str, u64)) {
        let mut base = self.offset - self.pending.len() as u64;
        self.offset += bytes.len() as u64;
        let mut rest = bytes;
        // A read from memory does not fail; it takes up to the next line end, or all.
        while rest.read_until(b'\n', &mut self.pending).is_ok() && self.pending.ends_with(b"\n") {
            let length = self.pending.len() as u64;
            let line = self.pending.strip_suffix(b"\n").unwrap_or_default();
            if self.skipping {
                self.skipping = false;
            } else if line.len() <= MAX_LINE_BYTES {
                on_line(&String::from_utf8_lossy(line), base);
            }
            self.pending.clear();
            base += length;
        }
        if self.pending.len() > MAX_LINE_BYTES {
            self.pending = Vec::new();
            self.skipping = true;
        }
    }

    // Reads the file from the offset up to `size`.
    fn read_pieces(&mut self, file: &File, size: u64, on_line: &mut dyn FnMut(&str, u64)) -> io::Result<()> {
        let mut buffer = vec![0; READ_BYTES];
        while self.offset < size {
            let most = usize::try_from(size - self.offset)
                .unwrap_or(READ_BYTES)
                .min(READ_BYTES);
            let read = file.read_at(buffer.get_mut(..most).unwrap_or_default(), self.offset)?;
            if read == 0 {
                break;
            }
            self.take_lines(buffer.get(..read).unwrap_or_default(), on_line);
        }
        Ok(())
    }
}

/// The whole lines of a file from the byte `from` up to `size`, each to `on_line` with the byte where it begins; gives
/// the byte after the last whole line.
pub fn each_line(file: &File, from: u64, size: u64, mut on_line: impl FnMut(&str, u64)) -> io::Result<u64> {
    let mut source = Source::new(None, from);
    source.read_pieces(file, size, &mut on_line)?;
    Ok(source.offset - source.pending.len() as u64)
}

/// The rotated file of `dir` that is the file of `dev` and `ino`: a log renamed by another process.
pub fn renamed_file(dir: &str, dev: u64, ino: u64) -> Option<String> {
    let files = rotated_logs(dir).into_iter().map(|name| js::path::join(&[dir, &name]));
    // One that is gone meanwhile is passed over.
    files
        .into_iter()
        .find(|file| fs::metadata(file).is_ok_and(|found| (found.dev(), found.ino()) == (dev, ino)))
}

type OnEntry = Box<dyn FnMut(Value, Place) + Send>;

// A renamed file that is still read: a writer that opened it just before the rename can still write into it.
struct Retired {
    file: File,
    source: Source,
    until: Instant,
}

// Who gets the entries, and whether they were cut off by a stop.
struct Sink {
    on_entry: OnEntry,
    cut: Arc<AtomicBool>,
}

impl Sink {
    // Reads the file on, up to `size`, and gives each line that is JSON.
    fn feed(&mut self, source: &mut Source, file: &File, size: u64) -> io::Result<()> {
        let (dev, ino) = source.id.unwrap_or_default();
        source.read_pieces(file, size, &mut |line, offset| {
            if self.cut.load(Ordering::Relaxed) || js::trim(line).is_empty() {
                return;
            }
            let Ok(entry) = js::parse_lossy(line) else {
                return;
            };
            // An entry that the owner of the follower cannot take loses itself alone, never the ones after it.
            catch_unwind(AssertUnwindSafe(|| (self.on_entry)(entry, Place { dev, ino, offset }))).ok();
        })
    }
}

// The follower without its timer.
struct Follow {
    file: String,
    sink: Sink,
    current: Source,
    retired: Vec<Retired>,
}

impl Follow {
    fn new(file: &str, on_entry: OnEntry, from: From, cut: Arc<AtomicBool>) -> Follow {
        let current = match from {
            From::Place(place) => Source::new(Some((place.dev, place.ino)), place.offset),
            From::Offset(offset) => match fs::metadata(file) {
                Ok(found) => Source::new(Some((found.dev(), found.ino())), offset),
                Err(_) => Source::new(None, 0),
            },
        };
        Follow {
            file: file.into(),
            sink: Sink { on_entry, cut },
            current,
            retired: Vec::new(),
        }
    }

    // The rest of a file that another process renamed since the last read; what is read next starts anew. A read that
    // fails keeps its place, and the next look tries again.
    fn leave_current(&mut self) -> io::Result<()> {
        let renamed = self
            .current
            .id
            .and_then(|(dev, ino)| renamed_file(&js::path::dirname(&self.file), dev, ino));
        // One that cannot be opened: its rest is lost.
        if let Some(file) = renamed.and_then(|file| File::open(file).ok()) {
            let size = file.metadata()?.len();
            self.sink.feed(&mut self.current, &file, size)?;
        }
        self.current = Source::new(None, 0);
        Ok(())
    }

    // Reads the renamed files that are still open again, and closes those whose time is over, or all with `force`.
    fn drain_retired(&mut self, force: bool, now: Instant) {
        let sink = &mut self.sink;
        self.retired.retain_mut(|item| {
            let last = force || now >= item.until;
            let size = item.file.metadata().map(|found| found.len());
            size.and_then(|size| sink.feed(&mut item.source, &item.file, size)).ok();
            !last
        });
    }

    // One look at the log. A file over `limit` is renamed after it was read. An error is tried again at the next look.
    fn poll(&mut self, limit: Option<u64>, now: Instant) -> io::Result<()> {
        self.drain_retired(false, now);
        // Gone, or not a file: the rest of a file that another process renamed is read first, then whatever appears
        // here next is read from its start. Inode numbers are reused on Linux, so the inode alone cannot tell.
        let Some(found) = fs::metadata(&self.file).ok().filter(|found| found.is_file()) else {
            return self.leave_current();
        };
        let (id, size) = ((found.dev(), found.ino()), found.len());
        if self.current.id.is_some_and(|known| known != id) {
            self.leave_current()?;
        }
        if size < self.current.offset {
            self.current = Source::new(None, 0);
        }
        self.current.id = Some(id);
        let limit = limit.unwrap_or(u64::MAX);
        if size == self.current.offset && size <= limit {
            return Ok(());
        }
        let file = File::open(&self.file)?;
        self.sink.feed(&mut self.current, &file, size)?;
        if size > limit {
            let Follow {
                file: path,
                sink,
                current,
                retired,
            } = self;
            rotate_audit(path, limit, time::now_ms(), |_| {
                let mut source = std::mem::replace(current, Source::new(None, 0));
                let size = file.metadata().map(|found| found.len());
                if size.and_then(|size| sink.feed(&mut source, &file, size)).is_ok() {
                    retired.push(Retired {
                        file,
                        source,
                        until: now + RETIRE,
                    });
                }
            });
        }
        Ok(())
    }
}

/// A follower that runs, on a thread of its own.
///
/// - `stop` blocks: it waits for a look that is under way and reads the rest on the calling thread. Async code calls it
///   in `spawn_blocking` or `block_in_place`, and `on_entry` never calls it: it would wait for itself.
/// - Its drop does not wait: the entry that is under way ends, nothing comes after it, and the files are closed.
pub struct Follower {
    follow: Arc<Mutex<Follow>>,
    cut: Arc<AtomicBool>,
    // Its drop wakes the thread, which then ends.
    timer: Mutex<Option<mpsc::Sender<()>>>,
}

fn locked<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Follows a log from `from` on: it is looked at every `interval`, and each line that is JSON comes to `on_entry`, one
/// at a time. With `max_bytes`, a file over it is renamed by `rotate_audit` after it was read. The error is that of a
/// thread that the system does not give.
pub fn start_follower(
    file: &str,
    on_entry: impl FnMut(Value, Place) + Send + 'static,
    from: From,
    interval: Duration,
    max_bytes: Option<u64>,
) -> io::Result<Follower> {
    let cut = Arc::new(AtomicBool::new(false));
    let follow = Arc::new(Mutex::new(Follow::new(file, Box::new(on_entry), from, cut.clone())));
    let (timer, ended) = mpsc::channel();
    let shared = follow.clone();
    std::thread::Builder::new().name("log".into()).spawn(move || {
        while ended.recv_timeout(interval) == Err(RecvTimeoutError::Timeout) {
            let mut follow = locked(&shared);
            // A stop came while the lock was waited for: it reads the last time itself.
            if ended.try_recv() == Err(mpsc::TryRecvError::Disconnected) {
                break;
            }
            follow.poll(max_bytes, Instant::now()).ok();
        }
    })?;
    Ok(Follower {
        follow,
        cut,
        timer: Mutex::new(Some(timer)),
    })
}

impl Follower {
    /// Ends the follower; with `read` it reads a last time, on this thread, and renames nothing. After it no entry
    /// comes. It waits for a look that is under way, so it is never called from `on_entry`, and async code calls it in
    /// `spawn_blocking` or `block_in_place`.
    pub fn stop(&self, read: bool) {
        locked(&self.timer).take();
        if !read {
            self.cut.store(true, Ordering::Relaxed);
        }
        let mut follow = locked(&self.follow);
        if read {
            follow.poll(None, Instant::now()).ok();
            follow.drain_retired(true, Instant::now());
        } else {
            follow.retired.clear();
        }
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        // Not the lock: the drop never waits. The thread ends after the line it is at, and closes the files.
        self.cut.store(true, Ordering::Relaxed);
        locked(&self.timer).take();
    }
}
