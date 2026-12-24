//! src/web/process.js: the side of `start` of the page process. The page runs in a process of its own, which start begins
//! and ends. Nothing here may hold up, end or outlive start: no error of the page becomes an error of start, nothing
//! waits for the page but the one wait for its address, and the page is ended with SIGKILL. The texts of a failure hold
//! no path, host or stack.

use std::collections::VecDeque;
use std::io::ErrorKind;
use std::os::fd::AsRawFd;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ksp_base::self_part::{PART_VARIABLE, Part};
use ksp_base::started::{self, Noted};
use ksp_base::traits::{self, Stop};
use ksp_base::{Env, Object, exec, js};
use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::net::unix::pipe;
use tokio::process::{Child, ChildStdout};
use tokio::sync::{Notify, mpsc, oneshot, watch};

use crate::lock::{prepare, refusal};

/// How long start waits for the address of the page.
const READY: Duration = Duration::from_millis(5000);
/// More than this many bytes waiting for the page on its standard input: the page is ended.
const MAX_WAITING: usize = 64 * 1024;
/// A line between start and the page is at most this long; a longer one is dropped.
pub(crate) const MAX_LINE: usize = 64 * 1024;
// The only variables the page gets.
const PAGE_ENV: [&str; 5] = [
    "HOME",
    "KSPROXY_CONFIG_DIR",
    "XDG_CONFIG_HOME",
    "KSPROXY_STATE_DIR",
    "TZ",
];

/// What the page process tells after its address.
pub enum PageEvent {
    /// One object that it wrote: a rule test.
    Line(Object),
    /// It ended by itself. Not sent after the page was dropped.
    Ended,
}

// The most events that wait for start before the reading of the page pauses.
const WAITING_EVENTS: usize = 64;
// How often it is looked whether the page has ended.
const LOOK: Duration = Duration::from_millis(50);
// How long the output of a page that has ended is still read: another process can hold its end of the pipe.
const LAST_WORDS: Duration = Duration::from_millis(200);

const NO_START: &str = "the page process did not start";
const ENDED: &str = "the page process ended";
const STOPPED: &str = "a stop was asked";

// What the page, its reader and its writer share.
struct Process {
    child: Mutex<Child>,
    // close() was called: nothing more is read, written or told.
    closed: watch::Sender<bool>,
    // The standard input of the page; None once nothing more goes to it.
    input: Mutex<Option<Input>>,
    // Told when bytes wait.
    more: Notify,
}

// The pipe to the page, and what it did not take yet.
struct Input {
    pipe: Arc<pipe::Sender>,
    waiting: VecDeque<u8>,
}

impl Process {
    fn child(&self) -> MutexGuard<'_, Child> {
        self.child.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn input(&self) -> MutexGuard<'_, Option<Input>> {
        self.input.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }

    // The page is ended: once, never waited for. A process that was reaped is not signalled: its pid may be another's.
    fn close(&self) {
        if self.closed.send_replace(true) {
            return;
        }
        self.child().start_kill().ok();
        self.input().take();
    }
}

// Writes to the pipe what it takes at once, and gives how much that was. Not by tokio: before it has looked at the pipe
// it takes it as full.
fn write_now(pipe: &pipe::Sender, bytes: &[u8]) -> usize {
    // SAFETY: the descriptor is open as long as the pipe, which does not block, and the bytes are those of the slice.
    let taken = unsafe { libc::write(pipe.as_raw_fd(), bytes.as_ptr().cast(), bytes.len()) };
    usize::try_from(taken).unwrap_or(0)
}

/// The running page. **Drop:** SIGKILL to the process and both pipes closed; it never waits.
pub struct Page {
    address: String,
    process: Arc<Process>,
}

impl Drop for Page {
    fn drop(&mut self) {
        self.close();
    }
}

impl Page {
    /// `http://127.0.0.1:PORT/#k=KEY`: it holds the key of the page, so it goes to the owner's terminal only.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// One line to the page; never waits. A page that does not take them is ended.
    pub fn send(&self, line: &Value) {
        let text = js::stringify(line);
        if self.process.is_closed() || js::len(&text) > MAX_LINE {
            return;
        }
        if self.write(text + "\n") > MAX_WAITING {
            self.close();
        }
    }

    // Gives how many bytes wait after this line.
    fn write(&self, line: String) -> usize {
        let mut input = self.process.input();
        let Some(input) = input.as_mut() else {
            return 0;
        };
        // As Node, only what the pipe does not take now waits, and only that counts.
        let taken = if input.waiting.is_empty() {
            write_now(&input.pipe, line.as_bytes())
        } else {
            0
        };
        input.waiting.extend(line.as_bytes().get(taken..).unwrap_or_default());
        if !input.waiting.is_empty() {
            self.process.more.notify_one();
        }
        input.waiting.len()
    }

    fn close(&self) {
        self.process.close();
    }
}

/// Takes bytes as they come and gives each whole line of at most `max` characters. A longer line is dropped whole, also
/// its part after the limit.
pub(crate) struct Lines {
    rest: Vec<u8>,
    skipping: bool,
    max: usize,
}

impl Lines {
    pub(crate) fn new(max: usize) -> Lines {
        Lines {
            rest: Vec::new(),
            skipping: false,
            max,
        }
    }

    // The length of JavaScript is at most that in bytes, and at least a third of it.
    fn fits(&self, line: &[u8]) -> bool {
        line.len() <= self.max || (line.len() / 3 <= self.max && js::len(&String::from_utf8_lossy(line)) <= self.max)
    }

    pub(crate) fn take(&mut self, chunk: &[u8], on_line: &mut dyn FnMut(&str)) {
        let mut pieces = chunk.split(|byte| *byte == b'\n').peekable();
        while let Some(piece) = pieces.next() {
            if !self.skipping {
                self.rest.extend_from_slice(piece);
            }
            // The last piece has no end yet.
            if pieces.peek().is_none() {
                break;
            }
            if !std::mem::take(&mut self.skipping) && self.fits(&self.rest) {
                on_line(&String::from_utf8_lossy(&self.rest));
            }
            self.rest.clear();
        }
        // A character that is not whole yet counts as one here, and no longer line can become a short one.
        let cut = self.rest.len().saturating_sub(3);
        if !self.fits(self.rest.get(..cut).unwrap_or_default()) {
            self.rest = Vec::new();
            self.skipping = true;
        }
    }
}

/// The object of one line, or None when it is not JSON or not a plain object.
pub(crate) fn parse_line(text: &str) -> Option<Object> {
    match js::parse_lossy(text) {
        Ok(Value::Object(line)) => Some(line),
        _ => None,
    }
}

// The environment of the page: only the names of PAGE_ENV that are set.
fn page_env(env: &Env) -> Env {
    let set = PAGE_ENV
        .iter()
        .filter_map(|name| Some(((*name).to_owned(), env.get(*name)?.clone())));
    set.collect()
}

// The address that a line of the page tells, or None for a line that is not a well-formed {ready: {port, key}}.
fn address_of(line: &Object) -> Option<String> {
    let ready = line.get("ready")?;
    let port = ready.get("port")?.as_u64().filter(|port| (1..=65535).contains(port))?;
    let key = ready.get("key")?.as_str()?;
    let hex = key.len() == 64 && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    hex.then(|| format!("http://127.0.0.1:{port}/#k={key}"))
}

fn spawn(program: &str, args: &[&str], env: &Env) -> Option<(Child, Noted)> {
    let mut env = page_env(env);
    env.insert(PART_VARIABLE.into(), Part::Page.value().into());
    let mut command = tokio::process::Command::from(exec::command(program, &env));
    command.args(args);
    // Standard error is not read: it could say a path.
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    command.kill_on_drop(true);
    // A session of its own, so that Ctrl-C at the terminal does not end it first, and it cannot ask on the terminal.
    // SAFETY: the closure runs in the child before exec and only calls setsid, which is safe there.
    unsafe {
        command.pre_exec(|| match libc::setsid() {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    let starting = started::starting()?;
    let child = started::spawn_alone(|| command.spawn()).ok()?;
    let noted = starting.noted(
        child.id(),
        &started::Program {
            program,
            group: true,
            started_at: None,
            socket: None,
        },
    );
    Some((child, noted))
}

// A lower priority is only a wish.
fn yield_priority(pid: Option<u32>) {
    if let Some(pid) = pid {
        // SAFETY: setpriority takes three numbers.
        unsafe { libc::setpriority(libc::PRIO_PROCESS, pid, 10) };
    }
}

// Writes what waits for the page, as the pipe takes it, until the page is closed.
async fn write_waiting(process: Arc<Process>, pipe: Arc<pipe::Sender>) {
    let mut closed = process.closed.subscribe();
    let writes = async {
        loop {
            if process.input().as_ref().is_none_or(|input| input.waiting.is_empty()) {
                process.more.notified().await;
                continue;
            }
            let mut failed = pipe.writable().await.is_err();
            if let Some(input) = process.input().as_mut() {
                match pipe.try_write(input.waiting.as_slices().0) {
                    Ok(taken) => {
                        input.waiting.drain(..taken);
                    }
                    Err(error) => failed |= error.kind() != ErrorKind::WouldBlock,
                }
            }
            // A page that does not take it any more: it has ended, or it will.
            if failed {
                process.input().take();
            }
        }
    };
    tokio::select! {
        () = writes => {}
        _ = closed.wait_for(|closed| *closed) => {}
    }
}

// Reads what the page writes: first its address, to `ready`, then each object, to `events`; and watches for its end. It
// ends when the page has ended or was closed.
async fn read_lines(
    process: Arc<Process>,
    mut output: ChildStdout,
    noted: Noted,
    ready: oneshot::Sender<Result<String, &'static str>>,
    events: mpsc::Sender<PageEvent>,
) {
    let mut ready = Some(ready);
    let mut lines = Lines::new(MAX_LINE);
    let mut buffer = vec![0; 8192];
    let mut closed = process.closed.subscribe();
    let mut look = tokio::time::interval(LOOK);
    let mut open = true;
    let mut ended: Option<tokio::time::Instant> = None;
    loop {
        let mut found = Vec::new();
        tokio::select! {
            _ = closed.wait_for(|closed| *closed) => break,
            read = output.read(&mut buffer), if open => match read {
                Ok(read) if read > 0 => {
                    let chunk = buffer.get(..read).unwrap_or_default();
                    lines.take(chunk, &mut |line| found.extend(parse_line(line)));
                }
                _ => open = false,
            },
            _ = look.tick() => {}
        }
        for line in found {
            if let Some(sender) = ready.take_if(|_| address_of(&line).is_some()) {
                sender.send(address_of(&line).ok_or(ENDED)).ok();
            } else if ready.is_none() && !process.is_closed() {
                // A start that takes no events must not keep a page that is closed from being waited for.
                tokio::select! {
                    _ = events.send(PageEvent::Line(line)) => {}
                    _ = closed.wait_for(|closed| *closed) => {}
                }
            }
        }
        if ended.is_none() && !matches!(process.child().try_wait(), Ok(None)) {
            ended = Some(tokio::time::Instant::now());
        }
        if ended.is_some_and(|since| !open || since.elapsed() >= LAST_WORDS) {
            break;
        }
    }
    // Reaped by now, or killed by close: the list of this process forgets it once it is gone.
    let gone = async {
        while matches!(process.child().try_wait(), Ok(None)) {
            tokio::time::sleep(LOOK).await;
        }
    };
    gone.await;
    noted.forget();
    if let Some(sender) = ready {
        sender.send(Err(ENDED)).ok();
    } else if !process.is_closed() {
        events.send(PageEvent::Ended).await.ok();
    }
}

async fn open_with(
    program: &str,
    args: &[&str],
    env: &Env,
    wait: Duration,
    stop: Option<Stop>,
) -> Result<(Page, mpsc::Receiver<PageEvent>), String> {
    let (mut child, noted) = spawn(program, args, env).ok_or(NO_START)?;
    yield_priority(child.id());
    let (input, output) = (child.stdin.take(), child.stdout.take());
    let pipe = input.and_then(|input| input.into_owned_fd().ok());
    let pipe = pipe.and_then(|fd| pipe::Sender::from_owned_fd(fd).ok()).map(Arc::new);
    let process = Arc::new(Process {
        child: Mutex::new(child),
        closed: watch::Sender::new(false),
        input: Mutex::new(pipe.as_ref().map(|pipe| Input {
            pipe: Arc::clone(pipe),
            waiting: VecDeque::new(),
        })),
        more: Notify::new(),
    });
    // From here every way out that does not give the page drops it, which ends the process.
    let mut page = Page {
        address: String::new(),
        process: Arc::clone(&process),
    };
    let (pipe, output) = pipe.zip(output).ok_or(NO_START)?;
    let (tell_ready, told) = oneshot::channel();
    let (events, received) = mpsc::channel(WAITING_EVENTS);
    tokio::spawn(write_waiting(Arc::clone(&process), pipe));
    tokio::spawn(read_lines(process, output, noted, tell_ready, events));
    let stopped = async {
        match stop {
            Some(stop) => traits::stopped(stop).await,
            None => std::future::pending().await,
        }
    };
    let address = tokio::select! {
        biased;
        () = stopped => Err(STOPPED.to_owned()),
        told = told => told.unwrap_or(Err(ENDED)).map_err(str::to_owned),
        () = tokio::time::sleep(wait) => Err(format!("no address within {} s", wait.as_millis().div_ceil(1000))),
    };
    page.address = address?;
    Ok((page, received))
}

/// `openPage`: starts this program as the page (`KSPROXY_PART=page`) and waits for its address. The error is the reason,
/// without a path or a host. `stop` ends the wait; a future that is dropped ends the process too.
pub async fn open_page(env: &Env, stop: Option<Stop>) -> Result<(Page, mpsc::Receiver<PageEvent>), String> {
    if let Some(reason) = refusal(env, None) {
        return Err(reason.into());
    }
    prepare(env);
    let program = std::env::current_exe().map_err(|_| NO_START)?;
    open_with(program.to_str().ok_or(NO_START)?, &[], env, READY, stop).await
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
