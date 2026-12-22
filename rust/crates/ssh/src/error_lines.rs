//! `routeMasterStderr` and `followErrors` of src/kinds/ssh/master.js: where the lines go that the ssh of a connection
//! writes on its standard error, when the terminal is a screen that must not be written over (`start --interactive`).
//!
//! The ssh stays in the background after its open (-f) and keeps its standard error for as long as it lives, so that is
//! a file next to its socket, never the terminal. The file is read again every half second while the socket is there.

use crate::connection_words::ConnectionMask;
use ksp_base::js;
use ksp_base::traits::MasterOpen;
use std::collections::HashMap;
use std::fs::{self, File};
use std::os::unix::fs::FileExt;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;

/// Gets each line.
pub type Route = Arc<dyn Fn(&str) + Send + Sync>;

static ROUTED: Mutex<Option<Route>> = Mutex::new(None);

const MAX_ERROR_BYTES: u64 = 65536;
const MAX_ERROR_LINES: usize = 50;
const ERROR_POLL: Duration = Duration::from_millis(500);
/// How long a reader waits for the socket to appear (the open may ask a question first), more than the limit of an open.
const SOCKET_WAIT: Duration = Duration::from_millis(150_000);

/// From now on each line goes to the function; None: the ssh writes on the terminal.
pub fn route_master_stderr(route: Option<Route>) {
    *lock(&ROUTED) = route;
}

pub(crate) fn route() -> Option<Route> {
    lock(&ROUTED).clone()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The readers by their file: a reader for a file ends the earlier one of that file, so that an open again never says
/// an old line twice.
static READERS: LazyLock<Mutex<HashMap<String, Arc<ErrorLines>>>> = LazyLock::new(Mutex::default);

/// Reads the new lines of one file, from its end at the start. At most `MAX_ERROR_BYTES` and `MAX_ERROR_LINES` are
/// given, then one line says that more were not shown: a server cannot fill the log with its banner.
pub(crate) struct ErrorLines {
    file: String,
    socket: String,
    say: Box<dyn Fn(&str) + Send + Sync>,
    state: Mutex<State>,
    ended: watch::Sender<bool>,
}

struct State {
    offset: u64,
    taken: u64,
    lines: usize,
    capped: bool,
    /// What came after the last line end.
    rest: Vec<u8>,
    /// The socket was there.
    seen: bool,
    began: Instant,
}

impl ErrorLines {
    pub(crate) fn follow(file: &str, open: &MasterOpen<'_>, route: Route) -> Arc<ErrorLines> {
        let mask = ConnectionMask::new(open.host, open.extra, open.options);
        // The reader outlives the open and its `hide`; the one private path that this ssh knows is that of its key.
        let key = open.identity_file.map(|key| (key.to_owned(), (open.hide)(key)));
        let say = move |line: &str| {
            let hidden = key.as_ref().map(|(key, hidden)| line.replace(key.as_str(), hidden));
            route(&mask.apply(hidden.as_deref().unwrap_or(line)));
        };
        let reader = Arc::new(ErrorLines {
            file: file.into(),
            socket: open.socket.into(),
            say: Box::new(say),
            state: Mutex::new(State {
                // At a first open the ssh makes the file.
                offset: fs::metadata(file).map_or(0, |stat| stat.len()),
                taken: 0,
                lines: 0,
                capped: false,
                rest: Vec::new(),
                seen: false,
                began: Instant::now(),
            }),
            ended: watch::channel(false).0,
        });
        let before = lock(&READERS).insert(file.into(), reader.clone());
        if let Some(before) = before {
            before.stop();
        }
        let reading = reader.clone();
        tokio::spawn(async move {
            let mut ended = reading.ended.subscribe();
            while tokio::time::timeout(ERROR_POLL, ended.wait_for(|on| *on))
                .await
                .is_err()
            {
                reading.read();
            }
        });
        reader
    }

    pub(crate) fn stop(&self) {
        self.ended.send_replace(true);
        let mut readers = lock(&READERS);
        if readers
            .get(&self.file)
            .is_some_and(|reader| std::ptr::eq(&**reader, self))
        {
            readers.remove(&self.file);
        }
    }

    /// Gives what is new, and ends the reader when the file or the socket is gone.
    pub(crate) fn read(&self) {
        let mut state = lock(&self.state);
        let Ok(size) = fs::metadata(&self.file).map(|stat| stat.len()) else {
            self.stop();
            return;
        };
        if size > state.offset && state.taken >= MAX_ERROR_BYTES {
            state.capped = true;
        } else if size > state.offset {
            let want = (size - state.offset).min(MAX_ERROR_BYTES - state.taken);
            // At most 64 KiB.
            let mut piece = vec![0u8; usize::try_from(want).unwrap_or_default()];
            let read = File::open(&self.file).and_then(|file| file.read_exact_at(&mut piece, state.offset));
            if read.is_ok() {
                state.offset += want;
                state.taken += want;
                state.rest.extend(piece);
                self.give(&mut state);
            }
        }
        if fs::metadata(&self.socket).is_ok() {
            state.seen = true;
        } else if state.seen || state.began.elapsed() > SOCKET_WAIT {
            self.stop();
            if state.capped {
                (self.say)("more lines of the ssh were not shown");
            }
        }
    }

    fn give(&self, state: &mut State) {
        while let Some(end) = state.rest.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = state.rest.drain(..=end).collect();
            let line = String::from_utf8_lossy(line.strip_suffix(b"\n").unwrap_or(&line)).into_owned();
            if js::trim(&line).is_empty() {
                continue;
            }
            if state.lines < MAX_ERROR_LINES {
                state.lines += 1;
                (self.say)(line.strip_suffix('\r').unwrap_or(&line));
            } else {
                state.capped = true;
            }
        }
    }
}
