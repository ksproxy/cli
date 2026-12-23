//! The repeats of a SIGKILL to a group (`session::kill_again`). On macOS one signal misses a child that is just being
//! forked, and the repeats take from a few ms to 100: too long for a worker that other streams need.

use ksp_base::session::{kill_again, signal_group};
use std::io;
use std::sync::{Mutex, PoisonError};
use tokio::runtime::Handle;

type Done = Box<dyn FnOnce() + Send>;

/// The groups that wait for their repeats. All that wait go into one call, however many streams end together.
pub(crate) struct Repeats {
    /// The first signal; a test gives one that answers as macOS.
    pub(crate) first: fn(i32) -> io::Result<()>,
    again: fn(&[i32]),
    queue: Mutex<Queue>,
}

struct Queue {
    groups: Vec<(i32, Done)>,
    /// Somebody works on the queue, and looks at it once more before the end.
    running: bool,
}

static REPEATS: Repeats = Repeats::new(kill_group, kill_again);

/// One SIGKILL to the group.
pub(crate) fn kill_group(leader: i32) -> io::Result<()> {
    signal_group(leader, libc::SIGKILL)
}

/// The repeats of this system; None where a signal misses none.
pub(crate) fn of_this_system() -> Option<&'static Repeats> {
    cfg!(target_os = "macos").then_some(&REPEATS)
}

impl Repeats {
    pub(crate) const fn new(first: fn(i32) -> io::Result<()>, again: fn(&[i32])) -> Self {
        Repeats {
            first,
            again,
            queue: Mutex::new(Queue {
                groups: Vec::new(),
                running: false,
            }),
        }
    }

    /// Repeats the signal to a group whose first one was sent, then calls `done`: on a thread that may wait when there
    /// is a runtime, else here.
    pub(crate) fn add(&'static self, group: i32, done: impl FnOnce() + Send + 'static) {
        {
            let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
            queue.groups.push((group, Box::new(done)));
            if std::mem::replace(&mut queue.running, true) {
                return;
            }
        }
        let work = Work(self);
        if let Ok(runtime) = Handle::try_current() {
            runtime.spawn_blocking(move || drop(work));
        }
    }

    /// Does here and now what waits in the queue: it never starts later when the runtime ends before a thread is free
    /// for it, and by then the numbers of its groups would be free.
    pub(crate) fn here(&self) {
        let groups = std::mem::take(&mut self.queue.lock().unwrap_or_else(PoisonError::into_inner).groups);
        if !groups.is_empty() {
            self.work(groups);
        }
    }

    /// Puts a group into the queue for whoever works on it next.
    pub(crate) fn wait(&self, group: i32, done: impl FnOnce() + Send + 'static) {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        queue.groups.push((group, Box::new(done)));
    }

    fn work(&self, groups: Vec<(i32, Done)>) {
        let leaders: Vec<i32> = groups.iter().map(|(group, _)| *group).collect();
        (self.again)(&leaders);
        for (_, done) in groups {
            done();
        }
    }
}

/// The work on the queue is done when this is dropped: also by a runtime that is ending, which drops a new task and
/// runs it no more.
struct Work(&'static Repeats);

impl Drop for Work {
    fn drop(&mut self) {
        loop {
            let groups = {
                let mut queue = self.0.queue.lock().unwrap_or_else(PoisonError::into_inner);
                if queue.groups.is_empty() {
                    queue.running = false;
                    return;
                }
                std::mem::take(&mut queue.groups)
            };
            self.0.work(groups);
        }
    }
}
