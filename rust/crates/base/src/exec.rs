//! src/exec.js: run a program with a time limit and an output limit.

use crate::Env;
use crate::js::{error_code, system_error};
use crate::session::{self, end_group, signal as send, signal_group};
use crate::started::{Noted, Program, spawn_alone, starting, take_signals_back};
use std::cmp::Ordering;
use std::collections::VecDeque;
use std::fs::OpenOptions;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;

/// The command of a program with this environment and no other variable. Every program that ksproxy starts is made by
/// this, so that none gets the variables of the process by inheritance (`KSPROXY_PART` among them).
// The one place that makes a command: it takes every inherited variable away.
#[allow(clippy::disallowed_methods)]
pub fn command(program: &str, env: &Env) -> Command {
    let mut command = Command::new(program);
    // A name with "=" or a byte 0 is none that a program can be given.
    command.env_clear().envs(
        env.iter()
            .filter(|(name, value)| !name.contains(['=', '\0']) && !value.contains('\0')),
    );
    // macOS marks a new pipe or socket close-on-exec only a moment after it is made (no pipe2, no SOCK_CLOEXEC), and a
    // program that another thread starts in that moment would keep it: the input of a client would never end, a socket
    // would stay open. Node starts programs there with POSIX_SPAWN_CLOEXEC_DEFAULT, which std cannot ask for.
    if cfg!(target_os = "macos") {
        standard_only(&mut command);
    }
    command
}

/// Marks every descriptor above 2 close-on-exec: what ksproxy inherited, as `3<secret` of the shell that started it,
/// goes to no program that it starts. ksproxy itself still reads it. `main` calls this first, before any thread.
pub fn keep_inherited_from_programs() {
    // Linux has one call for all of them since 5.11; an older kernel refuses it and they are marked one by one.
    #[cfg(target_os = "linux")]
    {
        const CLOSE_RANGE_CLOEXEC: libc::c_uint = 1 << 2;
        let (first, last): (libc::c_uint, libc::c_uint) = (3, libc::c_uint::MAX);
        // SAFETY: close_range takes three numbers, and with this flag it sets flags of descriptors and closes none.
        if unsafe { libc::syscall(libc::SYS_close_range, first, last, CLOSE_RANGE_CLOEXEC) } == 0 {
            return;
        }
    }
    mark_close_on_exec();
}

/// What `main` calls first, before any thread.
pub fn at_start() {
    keep_inherited_from_programs();
    take_signals_back();
}

// The program gets 0, 1 and 2 and no other descriptor: ksproxy hands over none on purpose. The child marks each one
// close-on-exec and closes none itself, since std reports a failed exec over one of them. It makes std fork where it
// would use posix_spawn, which takes a moment longer.
fn standard_only(command: &mut Command) {
    // Called here first: the first call of a name can go through dyld, which may take a lock that another thread held
    // when the child was forked.
    #[cfg(target_os = "macos")]
    {
        static CALLED: std::sync::Once = std::sync::Once::new();
        // SAFETY: with no buffer proc_pidinfo writes nothing; getdtablesize only reads the limit.
        CALLED.call_once(|| unsafe {
            libc::proc_pidinfo(libc::getpid(), libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0);
            libc::getdtablesize();
        });
    }
    // SAFETY: the closure runs in the child between fork and exec, where mark_close_on_exec makes system calls alone: it
    // takes no memory and no lock.
    unsafe {
        command.pre_exec(|| {
            mark_close_on_exec();
            Ok(())
        });
    }
}

// The highest descriptor that is looked for one by one, when the list of the open ones cannot be had: above what macOS
// allows a process by default (kern.maxfilesperproc), and still marked in well under a second.
const HIGHEST_DESCRIPTOR: libc::c_int = 1 << 18;

// Called between fork and exec: nothing here may take memory or a lock.
fn mark_close_on_exec() {
    #[cfg(target_os = "macos")]
    if mark_listed() {
        return;
    }
    // SAFETY: getdtablesize only reads the limit of this process.
    let limit = unsafe { libc::getdtablesize() };
    for descriptor in 3..limit.min(HIGHEST_DESCRIPTOR) {
        mark(descriptor);
    }
}

// The limit can be a million, so the open descriptors are asked for where the system tells them: false when there are
// more than the list takes.
#[cfg(target_os = "macos")]
fn mark_listed() -> bool {
    // SAFETY: a proc_fdinfo is two numbers, for which every byte 0 is a value.
    let mut list: [libc::proc_fdinfo; 1024] = unsafe { std::mem::zeroed() };
    let size = size_of_val(&list) as libc::c_int;
    // SAFETY: the system writes at most `size` bytes into the list; the call is one system call.
    let written =
        unsafe { libc::proc_pidinfo(libc::getpid(), libc::PROC_PIDLISTFDS, 0, list.as_mut_ptr().cast(), size) };
    if written <= 0 || written >= size {
        return false;
    }
    let count = written as usize / size_of::<libc::proc_fdinfo>();
    for open in list.iter().take(count).filter(|open| open.proc_fd > 2) {
        mark(open.proc_fd);
    }
    true
}

fn mark(descriptor: libc::c_int) {
    // SAFETY: fcntl reads and sets the flags of a descriptor; one that is not open answers -1.
    unsafe {
        let flags = libc::fcntl(descriptor, libc::F_GETFD);
        if flags >= 0 && flags & libc::FD_CLOEXEC == 0 {
            libc::fcntl(descriptor, libc::F_SETFD, flags | libc::FD_CLOEXEC);
        }
    }
}

/// Blocks its thread, up to the time limit: async code calls it in `spawn_blocking`.
///
/// Runs a program with this environment alone and waits for it, as `spawnSync` of Node with a time limit: its exit
/// code and standard output. The code is None when it was ended by a signal or by the time limit; None alone when it
/// could not start.
pub fn run_sync(program: &str, args: &[&str], env: &Env, timeout: Duration) -> Option<(Option<i32>, Vec<u8>)> {
    let mut command = command(program, env);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = spawn_alone(|| command.spawn()).ok()?;
    let deadline = Instant::now() + timeout;
    let (send, receive) = mpsc::channel();
    if let Some(mut stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            while let Ok(size @ 1..) = stdout.read(&mut chunk) {
                if send.send(chunk.get(..size).unwrap_or_default().to_vec()).is_err() {
                    break;
                }
            }
        });
    }
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(1)),
            _ => {
                // It may have ended since; either way it is gone after the wait.
                child.kill().ok();
                child.wait().ok();
                break None;
            }
        }
    };
    let mut out = Vec::new();
    // The output ends with the program, unless a program that it left holds it: then it is waited for until the time
    // limit of the call, and a moment more when that has passed.
    let end = deadline.max(Instant::now() + Duration::from_millis(100));
    while let Ok(chunk) = receive.recv_timeout(end.saturating_duration_since(Instant::now())) {
        out.extend(chunk);
    }
    Some((code, out))
}

/// Runs `ps` and blocks: async code calls it in `spawn_blocking`.
///
/// Every program that roots name and every program below them: the pid and start time of each, or None when `ps`
/// fails. A root is its pid and its start in milliseconds after the start of this process; NaN when it is not known.
pub fn programs_below(roots: &[(i32, f64)], ps: &str) -> Option<Vec<(i32, f64)>> {
    let rows = list_programs(ps)?;
    let mut found: Vec<(i32, f64)> = Vec::new();
    for row in &rows {
        // A root that started later than it says is another program with the same number. A start that is not known,
        // NaN, fits any.
        let root = roots.iter().find(|(pid, _)| *pid == row.pid);
        if root.is_some_and(|(_, start)| (row.start - start).partial_cmp(&SAME_START_MS) != Some(Ordering::Greater)) {
            found.push((row.pid, row.start));
        }
    }
    // `found` grows while it is walked. A pid is taken once, so a list that changed while it was read cannot loop.
    let mut at = 0;
    while let Some(&(above, _)) = found.get(at) {
        at += 1;
        for row in rows.iter().filter(|row| row.parent == above) {
            if !found.iter().any(|(pid, _)| *pid == row.pid) {
                found.push((row.pid, row.start));
            }
        }
    }
    Some(found)
}

/// Sends the signal to each pid; one that ended is passed over.
pub fn signal_each(pids: &[i32], signal: i32) {
    for &pid in pids {
        // It may have ended already.
        send(pid, signal).ok();
    }
}

/// Runs `ps` and blocks: async code calls it in `spawn_blocking`.
///
/// Kills the programs of `roots` and every program below them, and gives them as `programs_below` does.
pub fn end_programs(roots: Vec<(i32, f64)>) -> Vec<(i32, f64)> {
    let mut known = roots;
    let mut stopped: Vec<i32> = Vec::new();
    // Each is stopped before they are listed again, so that it starts no other, until a list has no new one.
    for _ in 0..END_TURNS {
        if let Some(below) = programs_below(&known, "ps") {
            known = below;
        }
        let fresh: Vec<i32> = known
            .iter()
            .map(|&(pid, _)| pid)
            .filter(|pid| !stopped.contains(pid))
            .collect();
        if fresh.is_empty() {
            break;
        }
        signal_each(&fresh, libc::SIGSTOP);
        stopped.extend(fresh);
    }
    signal_each(&known.iter().map(|&(pid, _)| pid).collect::<Vec<_>>(), libc::SIGKILL);
    known
}

/// What `run` runs a program with. `Options::new` gives the defaults.
pub struct Options<'a> {
    /// The environment of the program, the whole of it.
    pub env: &'a Env,
    pub cwd: Option<&'a str>,
    pub timeout: Duration,
    /// The most bytes kept of each stream.
    pub max_bytes: usize,
    /// How long the streams may stay open after the program ended.
    pub grace: Duration,
    /// Kills the program at once when it becomes true.
    pub stop: Option<watch::Receiver<bool>>,
    /// At the time limit the program is killed at once, with no SIGTERM before it: where Node has a timer of the caller
    /// that kills it, made before the timer of `run` and so always first.
    pub kill_at_limit: bool,
    /// Kills the program as soon as a stream passes `max_bytes`.
    pub stop_at_limit: bool,
    /// Keeps the last bytes of each stream too, whatever `max_bytes` kept.
    pub tail_bytes: usize,
    /// Written whole to standard input, a pipe that is then ended. Without it standard input is /dev/null.
    pub input: Option<Vec<u8>>,
    /// The program has the terminal of this process.
    pub inherit: bool,
    /// With `inherit`, standard error is appended to this file (mode 0600), not the terminal's.
    pub stderr_file: Option<&'a str>,
    /// For a credential command that may ask a question: standard input and error are those of this process, standard
    /// output is collected, and the program stays in this process group, as one in a group of its own cannot read the
    /// terminal. `inherit` and `input` are not used then.
    pub terminal: bool,
    /// With `terminal`, a signal to the program goes to every program below it too, and those that it did not end are
    /// killed when the run finishes.
    pub tree: bool,
    /// Called once, right after the spawn, with the pid; not when the spawn failed.
    pub on_spawn: Option<Box<dyn FnOnce(u32) + Send + 'a>>,
}

impl<'a> Options<'a> {
    /// The defaults of `run`.
    pub fn new(env: &'a Env) -> Self {
        Options {
            env,
            cwd: None,
            timeout: Duration::from_millis(60_000),
            max_bytes: 262_144,
            grace: Duration::from_millis(500),
            stop: None,
            kill_at_limit: false,
            stop_at_limit: false,
            tail_bytes: 0,
            input: None,
            inherit: false,
            stderr_file: None,
            terminal: false,
            tree: false,
            on_spawn: None,
        }
    }
}

/// What a run gave. `signal` is the name of the signal that ended the program, such as SIGKILL. `cut_off` is true when
/// the grace after the exit ended with a stream still open.
#[derive(Default)]
pub struct Ran {
    pub exit_code: Option<i32>,
    pub signal: Option<&'static str>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub stdout_bytes: u64,
    pub stderr_bytes: u64,
    pub stdout_tail: Option<Vec<u8>>,
    pub stderr_tail: Option<Vec<u8>>,
    pub truncated: bool,
    pub cut_off: bool,
    pub timed_out: bool,
    pub duration_ms: u64,
    pub spawn_error: Option<String>,
}

// By hand: the output of a credential command is the secret itself. The lengths only.
impl std::fmt::Debug for Ran {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let bytes = |count: usize| format_args!("{count} bytes").to_string();
        f.debug_struct("Ran")
            .field("exit_code", &self.exit_code)
            .field("signal", &self.signal)
            .field("stdout", &format_args!("{}", bytes(self.stdout.len())))
            .field("stderr", &format_args!("{}", bytes(self.stderr.len())))
            .field("truncated", &self.truncated)
            .field("cut_off", &self.cut_off)
            .field("timed_out", &self.timed_out)
            .field("duration_ms", &self.duration_ms)
            .field("spawn_error", &self.spawn_error)
            .finish_non_exhaustive()
    }
}

/// Runs a program. It never fails: a program that cannot be started is told in `spawn_error`.
pub async fn run(file: &str, args: &[&str], options: Options<'_>) -> Ran {
    let started = Instant::now();
    let mut ran = run_program(file, args, options).await;
    ran.duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    ran
}

/// PATH, HOME, LANG, LC_ALL and TMPDIR of `env`, with `own` its KSPROXY_ variables too, and `extra` over both.
pub fn minimal_env(env: &Env, extra: &Env, own: bool) -> Env {
    let mut out: Env = ["PATH", "HOME", "LANG", "LC_ALL", "TMPDIR"]
        .iter()
        .filter_map(|&key| Some((key.to_owned(), env.get(key)?.clone())))
        .collect();
    let ours = env.iter().filter(|(key, _)| own && key.starts_with("KSPROXY_"));
    out.extend(ours.chain(extra).map(|(k, v)| (k.clone(), v.clone())));
    out
}

// Two starts further apart than this, in milliseconds, are two programs. `ps` gives whole seconds.
const SAME_START_MS: f64 = 2000.0;
// How many times `end_programs` looks for a program that was started meanwhile.
const END_TURNS: usize = 5;

struct Row {
    pid: i32,
    parent: i32,
    // Milliseconds after the start of this process, so that a change of the clock moves none; NaN when it is not known.
    start: f64,
}

// The `ps` of busybox has no lstart, and is asked again without it.
fn list_programs(ps: &str) -> Option<Vec<Row>> {
    let path = std::env::var("PATH").ok();
    let env: Env = path.into_iter().map(|path| ("PATH".into(), path)).collect();
    let env = session::ps_env(&env);
    let limit = Duration::from_secs(2);
    let mut out = run_sync(ps, &["-A", "-o", "pid=", "-o", "ppid=", "-o", "lstart="], &env, limit)?;
    // No code when it took too long: it is not asked again then.
    if out.0.is_some_and(|code| code != 0) {
        out = run_sync(ps, &["-A", "-o", "pid=", "-o", "ppid="], &env, limit)?;
    }
    if out.0 != Some(0) {
        return None;
    }
    let text = String::from_utf8_lossy(&out.1);
    let rows: Vec<Row> = text
        .lines()
        .filter_map(|line| {
            let mut words = line.split_ascii_whitespace();
            let (pid, parent) = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);
            let start = session::parse_lstart(&words.collect::<Vec<_>>().join(" ")).map_or(f64::NAN, |ms| ms as f64);
            Some(Row { pid, parent, start })
        })
        .collect();
    let own_pid = i32::try_from(std::process::id()).ok()?;
    let own = rows
        .iter()
        .find(|row| row.pid == own_pid)
        .map_or(f64::NAN, |row| row.start);
    Some(
        rows.into_iter()
            .map(|row| Row {
                start: row.start - own,
                ..row
            })
            .collect(),
    )
}

// The first `max` bytes of a stream, and the last `tail` ones.
#[derive(Default)]
struct Kept {
    head: Vec<u8>,
    tail: VecDeque<u8>,
    bytes: u64,
    over: bool,
}

impl Kept {
    fn take(&mut self, chunk: &[u8], max: usize, tail: usize) {
        self.bytes += chunk.len() as u64;
        let room = max.saturating_sub(self.head.len());
        self.over |= chunk.len() > room;
        self.head
            .extend_from_slice(chunk.get(..room.min(chunk.len())).unwrap_or_default());
        if tail > 0 {
            self.tail
                .extend(chunk.get(chunk.len().saturating_sub(tail)..).unwrap_or_default());
            self.tail.drain(..self.tail.len().saturating_sub(tail));
        }
    }
}

// The signals of a run. A test refuses them, as the system does for a program that became another user.
fn to_group(leader: i32, signal: i32) -> std::io::Result<()> {
    #[cfg(test)]
    if tests::LEADER_REFUSED.get() {
        return Ok(());
    }
    #[cfg(test)]
    if tests::REFUSED.get() {
        return Err(std::io::Error::from_raw_os_error(libc::EPERM));
    }
    // A kill is one for good; another signal goes once, and the kill that follows it is for good.
    match signal {
        libc::SIGKILL => end_group(leader),
        _ => signal_group(leader, signal),
    }
}

fn to_program(pid: i32, signal: i32) -> std::io::Result<()> {
    #[cfg(test)]
    if tests::REFUSED.get() || tests::LEADER_REFUSED.get() {
        return Err(std::io::Error::from_raw_os_error(libc::EPERM));
    }
    send(pid, signal)
}

// What a signal of a run goes to.
struct Target {
    // None when the pid is not known, which a spawn that succeeded always gives.
    pid: Option<i32>,
    // It leads a group of its own.
    grouped: bool,
    exited: bool,
    // Signal the programs below it too (`tree` with `terminal`).
    tree: bool,
    below: Vec<(i32, f64)>,
    // The group took a kill and the program itself refused it: until when it may still end, and why the run is over then.
    unanswered: Option<(Instant, String)>,
}

// How long such a program has, as one that waits for its helper (`sudo -u` back to the own user) takes a moment to end.
const END_WAIT: Duration = Duration::from_secs(1);

impl Target {
    // Why the run is over, when the program itself refuses the signal, as one that became another user does (`sudo`):
    // `kill EPERM`, as the 'error' of `child.kill()` in Node, which ends the run there. Waiting would have no end.
    async fn signal(&mut self, signal: i32) -> Option<String> {
        let pid = self.pid?;
        if self.grouped {
            let sent = to_group(pid, signal);
            if self.exited {
                return None;
            }
            // A group that took the signal may have done so by another member alone, so the program is asked too: the
            // signal reached what it could, and after a kill the program has a moment to end.
            if sent.is_ok() {
                if signal == libc::SIGKILL
                    && let Some(why) = refusal(to_program(pid, 0))
                {
                    self.unanswered.get_or_insert((Instant::now() + END_WAIT, why));
                }
                return None;
            }
            // Its time runs: a group that is empty of others by now says nothing new.
            return refusal(to_program(pid, signal)).filter(|_| self.unanswered.is_none());
        }
        if self.exited {
            return None;
        }
        if self.tree {
            // Listed before the signal: once the program ended, they are no longer below it. `ps` runs on a thread that
            // may wait.
            let mut roots = self.below.clone();
            roots.push((pid, f64::NAN));
            let below = tokio::task::spawn_blocking(move || signal_below(roots, signal)).await;
            self.below = below.unwrap_or_default();
            self.below.retain(|&(other, _)| other != pid);
        }
        refusal(to_program(pid, signal))
    }
}

// A program that is gone refuses nothing.
fn refusal(sent: std::io::Result<()>) -> Option<String> {
    let error = sent.err().filter(|error| error.raw_os_error() != Some(libc::ESRCH))?;
    Some(format!(
        "kill {}",
        error_code(&error).map_or_else(|| error.to_string(), Into::into)
    ))
}

// Signals what is below the programs of `roots`, and gives them all.
fn signal_below(roots: Vec<(i32, f64)>, signal: i32) -> Vec<(i32, f64)> {
    if signal == libc::SIGKILL {
        return end_programs(roots);
    }
    let below = programs_below(&roots, "ps").unwrap_or_else(|| roots.clone());
    let others = below
        .iter()
        .map(|&(pid, _)| pid)
        .filter(|pid| !roots.iter().any(|(root, _)| root == pid));
    signal_each(&others.collect::<Vec<_>>(), signal);
    below
}

// The end of a run, also of one whose future is dropped: the group goes, and it leaves the list of this process.
struct Ending {
    target: Target,
    listed: Option<Noted>,
}

impl Drop for Ending {
    fn drop(&mut self) {
        let target = &mut self.target;
        // Only here for a run that is dropped: one that ends by itself has no program left below it.
        if target.tree
            && !target.exited
            && let Some(pid) = target.pid
        {
            target.below.push((pid, f64::NAN));
        }
        if let Some(pid) = target.pid {
            if target.grouped {
                // The group may be gone already.
                end_group(pid).ok();
            } else if !target.exited && !target.tree {
                send(pid, libc::SIGKILL).ok();
            }
        }
        if let Some(listed) = self.listed.take() {
            listed.forget();
        }
        // Here and now, though `ps` takes its time: this is only for a run that is given up, and work handed to a
        // runtime that is going often never runs.
        if !target.below.is_empty() {
            end_programs(std::mem::take(&mut target.below));
        }
    }
}

/// The name of a signal that can end a program, such as "SIGKILL", or None for one that is not in the list.
pub fn signal_name(signal: i32) -> Option<&'static str> {
    let names = [
        (libc::SIGHUP, "SIGHUP"),
        (libc::SIGINT, "SIGINT"),
        (libc::SIGQUIT, "SIGQUIT"),
        (libc::SIGILL, "SIGILL"),
        (libc::SIGTRAP, "SIGTRAP"),
        (libc::SIGABRT, "SIGABRT"),
        (libc::SIGBUS, "SIGBUS"),
        (libc::SIGFPE, "SIGFPE"),
        (libc::SIGKILL, "SIGKILL"),
        (libc::SIGUSR1, "SIGUSR1"),
        (libc::SIGSEGV, "SIGSEGV"),
        (libc::SIGUSR2, "SIGUSR2"),
        (libc::SIGPIPE, "SIGPIPE"),
        (libc::SIGALRM, "SIGALRM"),
        (libc::SIGTERM, "SIGTERM"),
        (libc::SIGXCPU, "SIGXCPU"),
        (libc::SIGXFSZ, "SIGXFSZ"),
        (libc::SIGSYS, "SIGSYS"),
    ];
    names
        .iter()
        .find(|(number, _)| *number == signal)
        .map(|&(_, name)| name)
}

// Whether a read would give something at once: output, or the end of it.
fn readable(stream: &Option<impl AsRawFd>) -> bool {
    stream.as_ref().is_some_and(|stream| {
        let mut asked = libc::pollfd {
            fd: stream.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: poll reads and writes the one entry that it is given, and with a time of 0 it returns at once.
        unsafe { libc::poll(&raw mut asked, 1, 0) > 0 }
    })
}

// How often the pipes are asked once the grace has passed. A program that has ended leaves no more than one pipe holds,
// which a few reads take; the bound is for a program left behind that goes on writing.
const LOOKS_AFTER_GRACE: u32 = 64;

async fn read_some<R: AsyncRead + Unpin>(stream: &mut Option<R>, buffer: &mut [u8]) -> usize {
    match stream {
        Some(stream) => stream.read(buffer).await.unwrap_or(0),
        None => std::future::pending().await,
    }
}

// Resolves when the stop signal is true; never without one, or when its sender is gone before.
async fn stopped(stop: &mut Option<watch::Receiver<bool>>) {
    if let Some(stop) = stop
        && stop.wait_for(|stop| *stop).await.is_ok()
    {
        return;
    }
    std::future::pending().await
}

async fn at(time: Option<Instant>) {
    match time {
        Some(time) => tokio::time::sleep_until(time.into()).await,
        None => std::future::pending().await,
    }
}

async fn run_program(file: &str, args: &[&str], mut options: Options<'_>) -> Ran {
    let mut ran = Ran::default();
    // shared: the whole terminal. grouped: a process group of its own, with every stream piped or ignored.
    let mixed = options.inherit && options.stderr_file.is_some() && !options.terminal;
    let shared = options.inherit && !options.terminal && !mixed;
    let grouped = !options.inherit && !options.terminal;
    let piped = grouped && options.input.is_some();
    let mut command = tokio::process::Command::from(command(file, options.env));
    command.args(args);
    if let Some(cwd) = options.cwd {
        command.current_dir(cwd);
    }
    if grouped {
        // As `detached: true` of Node: a session of its own, and so a group of its own. Without the session the program
        // would have the owner's terminal, and could ask on it or type into the owner's shell (TIOCSTI).
        // SAFETY: the closure runs in the child before exec and only calls setsid, which is safe there.
        unsafe {
            command.pre_exec(|| match libc::setsid() {
                -1 => Err(std::io::Error::last_os_error()),
                _ => Ok(()),
            });
        }
        command.stdin(if piped { Stdio::piped() } else { Stdio::null() });
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
    } else if options.terminal {
        command.stdout(Stdio::piped());
    } else if let Some(path) = options.stderr_file.filter(|_| mixed) {
        match OpenOptions::new().append(true).create(true).mode(0o600).open(path) {
            Ok(file) => command.stderr(file),
            Err(err) => {
                ran.spawn_error = Some(system_error(&err, "open", &[path]));
                return ran;
            }
        };
    }
    // The lock is held from before the spawn until the program is in the list.
    let Some(starting) = starting() else {
        ran.spawn_error = Some(format!("spawn {file}: ksproxy is ending"));
        return ran;
    };
    let mut child = match spawn_alone(|| command.spawn()) {
        Ok(child) => child,
        Err(err) => {
            let why = error_code(&err).map_or_else(|| err.to_string(), Into::into);
            ran.spawn_error = Some(format!("spawn {file} {why}"));
            return ran;
        }
    };
    let pid = child.id().and_then(|pid| i32::try_from(pid).ok());
    let target = Target {
        pid,
        grouped,
        exited: false,
        tree: options.tree && options.terminal,
        below: Vec::new(),
        unanswered: None,
    };
    let program = Program {
        program: file,
        group: true,
        started_at: None,
        socket: None,
    };
    let mut ending = Ending {
        target,
        listed: grouped.then(|| starting.noted(child.id(), &program)),
    };
    if let (Some(told), Some(pid)) = (options.on_spawn.take(), child.id()) {
        told(pid);
    }
    let writer = child.stdin.take().zip(options.input.take()).map(|(mut stdin, input)| {
        tokio::spawn(async move {
            // EPIPE when the program ends or closes its standard input without reading all of it: its exit code and
            // output are the result.
            stdin.write_all(&input).await.ok();
            stdin.shutdown().await.ok();
        })
    });

    let (mut stdout, mut stderr) = (child.stdout.take(), child.stderr.take());
    let mut kept = [Kept::default(), Kept::default()];
    let mut buffers = [vec![0u8; 65536], vec![0u8; 65536]];
    let [out_buffer, err_buffer] = &mut buffers;
    let mut time_limit = Instant::now().checked_add(options.timeout);
    let (mut kill_at, mut grace_at) = (None, None);
    let mut refused = None;
    let mut looks = 0;
    while refused.is_none() && (!ending.target.exited || stdout.is_some() || stderr.is_some()) {
        let unanswered = ending.target.unanswered.as_ref().filter(|_| !ending.target.exited);
        let give_up = unanswered.map(|&(until, _)| until);
        tokio::select! {
            () = at(give_up) => refused = ending.target.unanswered.take().map(|(_, why)| why),
            () = stopped(&mut options.stop) => {
                options.stop = None;
                refused = ending.target.signal(libc::SIGKILL).await;
            }
            size = read_some(&mut stdout, out_buffer) => {
                if size == 0 {
                    stdout = None;
                } else {
                    kept[0].take(out_buffer.get(..size).unwrap_or_default(), options.max_bytes, options.tail_bytes);
                    if kept[0].over && options.stop_at_limit {
                        refused = ending.target.signal(libc::SIGKILL).await;
                    }
                }
            }
            size = read_some(&mut stderr, err_buffer) => {
                if size == 0 {
                    stderr = None;
                } else {
                    kept[1].take(err_buffer.get(..size).unwrap_or_default(), options.max_bytes, options.tail_bytes);
                    if kept[1].over && options.stop_at_limit {
                        refused = ending.target.signal(libc::SIGKILL).await;
                    }
                }
            }
            status = child.wait(), if !ending.target.exited => {
                ending.target.exited = true;
                match status {
                    Ok(status) => {
                        ran.exit_code = status.code();
                        ran.signal = status.signal().and_then(signal_name);
                    }
                    Err(err) => ran.spawn_error = Some(err.to_string()),
                }
                if !shared {
                    grace_at = Instant::now().checked_add(options.grace);
                }
            }
            () = at(time_limit) => {
                time_limit = None;
                ran.timed_out = true;
                if options.kill_at_limit {
                    refused = ending.target.signal(libc::SIGKILL).await;
                } else {
                    refused = ending.target.signal(libc::SIGTERM).await;
                    kill_at = Instant::now().checked_add(Duration::from_secs(2));
                }
            }
            () = at(kill_at) => {
                kill_at = None;
                refused = ending.target.signal(libc::SIGKILL).await;
            }
            () = at(grace_at) => {
                // The thread may have stood still over the grace, with output or its end there to be read: that is
                // read first, whichever of the two was looked at first.
                if looks < LOOKS_AFTER_GRACE && (readable(&stdout) || readable(&stderr)) {
                    looks += 1;
                    grace_at = Instant::now().checked_add(Duration::from_millis(1));
                } else {
                    ran.cut_off = true;
                    break;
                }
            }
        }
    }
    if !ending.target.below.is_empty() {
        let below = std::mem::take(&mut ending.target.below);
        tokio::task::spawn_blocking(move || end_programs(below)).await.ok();
    }
    drop(ending);
    if let Some(writer) = writer {
        writer.abort();
    }
    let [out, err] = kept;
    ran.truncated = out.over || err.over;
    ran.stdout_bytes = out.bytes;
    ran.stderr_bytes = err.bytes;
    if options.tail_bytes > 0 {
        ran.stdout_tail = Some(out.tail.into());
        ran.stderr_tail = Some(err.tail.into());
    }
    if refused.is_some() {
        // Node gives no output here, only how much there was.
        ran.spawn_error = refused;
        ran.stdout_tail = None;
        ran.stderr_tail = None;
        return ran;
    }
    ran.stdout = out.head;
    ran.stderr = err.head;
    ran
}

#[cfg(test)]
mod tests {
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

    use super::*;
    use crate::answers;
    use crate::session::{pid_gone, signal};
    use serde_json::Value;

    std::thread_local! {
        pub(super) static REFUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        // The program alone refuses, and a signal to its group reaches another member, which is ours.
        pub(super) static LEADER_REFUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    fn sh(script: &str, env: &Env, timeout: u64) -> Option<(Option<i32>, Vec<u8>)> {
        run_sync("/bin/sh", &["-c", script], env, Duration::from_millis(timeout))
    }

    #[test]
    fn run_sync_gives_the_code_and_the_output() {
        let env = Env::from([("WORD".into(), "hi".into())]).with_state_folder("/t");
        assert_eq!(
            sh("printf %s \"$WORD$HOME\"; echo no >&2; exit 3", &env, 5000),
            Some((Some(3), b"hi".to_vec()))
        );
        assert_eq!(
            run_sync("/nonexistent/program", &[], &env, Duration::from_secs(1)),
            None
        );
        let started = Instant::now();
        assert_eq!(sh("echo a; exec sleep 60", &env, 2000), Some((None, b"a\n".to_vec())));
        // A program that is left holding the output does not hold the caller.
        assert_eq!(sh("sleep 60 & echo b", &env, 2000), Some((Some(0), b"b\n".to_vec())));
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "waited for a sleep of 60 s"
        );
    }

    fn env() -> Env {
        Env::from([("PATH".into(), "/usr/bin:/bin".into())])
    }

    async fn script<'a>(script: &str, options: Options<'a>) -> Ran {
        run("/bin/sh", &["-c", script], options).await
    }

    fn text(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    fn gone_soon(pid: i32) -> bool {
        (0..500).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            pid_gone(pid) || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.contains(") Z "))
        })
    }

    // test/local-exec.test.js: the folder of a program.
    #[tokio::test]
    async fn a_program_starts_in_its_folder_or_in_that_of_ksproxy() {
        let dir = std::env::temp_dir().join(format!("ksp-exec-cwd-{}", tmp_names::tag()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap();
        let env = minimal_env(
            &crate::Env::from([("PATH".into(), "/usr/bin:/bin".into())]),
            &Default::default(),
            true,
        );
        let at = |cwd: Option<String>| {
            let env = env.clone();
            async move {
                let mut options = Options::new(&env);
                options.cwd = cwd.as_deref();
                run("/bin/pwd", &[], options).await
            }
        };
        let shown = |folder: &std::path::Path| format!("{}\n", folder.display()).into_bytes();
        let folder = dir.to_str().unwrap().to_owned();
        assert_eq!(at(Some(folder.clone())).await.stdout, shown(&dir));
        let here = std::fs::canonicalize(std::env::current_dir().unwrap()).unwrap();
        assert_eq!(at(None).await.stdout, shown(&here));
        let gone = at(Some(format!("{folder}/missing"))).await;
        assert!(gone.spawn_error.is_some() && gone.exit_code.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn minimal_env_answers_as_node() {
        answers::check("exec", "minimalEnv", |a| {
            let env = |i: usize| -> Env {
                let object = a.get(i).and_then(Value::as_object).cloned().unwrap_or_default();
                object
                    .into_iter()
                    .filter_map(|(k, v)| Some((k, v.as_str()?.to_owned())))
                    .collect()
            };
            let own = a.get(2).and_then(|o| o["own"].as_bool()).unwrap_or(true);
            let got = minimal_env(&env(0), &env(1), own);
            // In the order of the JavaScript: the five names, the KSPROXY_ ones as env had them, then extra.
            let mut order: Vec<String> = ["PATH", "HOME", "LANG", "LC_ALL", "TMPDIR"].map(String::from).to_vec();
            order.extend(a[0].as_object().into_iter().flatten().map(|(k, _)| k.clone()));
            order.extend(env(1).into_iter().map(|(key, _)| key));
            let mut object = crate::Object::new();
            for key in order {
                if let Some(value) = got.get(&key) {
                    object.insert(key, value.as_str().into());
                }
            }
            assert_eq!(object.len(), got.len());
            Ok(object.into())
        });
    }

    #[test]
    fn programs_below_answers_as_node() {
        answers::check("exec", "programsBelow", |a| {
            // The recorded pid is of no program; this one is above every limit of Linux.
            let found = programs_below(
                &[(4_248_625, -2000.0)],
                a.get(1).and_then(Value::as_str).unwrap_or("ps"),
            );
            Ok(found.map_or(Value::Null, |found| {
                answers::collection("map", found.iter().map(|&(p, s)| serde_json::json!([p, s])).collect())
            }))
        });
        answers::check("exec", "signalEach", |_| {
            signal_each(&[1 << 30, 4_248_625], libc::SIGTERM);
            Ok(answers::undefined())
        });
    }

    // test/exec.test.js
    #[tokio::test]
    async fn output_and_the_exit_code_are_captured() {
        let env = env();
        let ran = script("printf hi; printf e >&2; exit 3", Options::new(&env)).await;
        assert_eq!(
            (text(&ran.stdout), text(&ran.stderr), ran.exit_code),
            ("hi".into(), "e".into(), Some(3))
        );
        assert!(!ran.timed_out && !ran.truncated && !ran.cut_off && ran.spawn_error.is_none() && ran.signal.is_none());
        let ran = run("/bin/echo", &["$(id); echo x"], Options::new(&env)).await;
        assert_eq!(text(&ran.stdout), "$(id); echo x\n", "no shell reads the arguments");
    }

    #[tokio::test]
    async fn the_output_is_cut_at_the_limit_and_the_tail_is_kept() {
        let env = env();
        let flood = "i=0; while [ $i -lt 500 ]; do printf 0123456789; i=$((i+1)); done; printf END";
        let ran = script(
            flood,
            Options {
                max_bytes: 1000,
                tail_bytes: 13,
                ..Options::new(&env)
            },
        )
        .await;
        assert_eq!((ran.stdout.len(), ran.truncated, ran.stdout_bytes), (1000, true, 5003));
        assert_eq!(text(&ran.stdout_tail.unwrap()), "0123456789END");
        assert_eq!(ran.stderr_tail.unwrap(), b"");
        for terminal in [false, true] {
            let options = Options {
                max_bytes: 1000,
                stop_at_limit: true,
                terminal,
                ..Options::new(&env)
            };
            let ran = script("exec yes", options).await;
            assert_eq!(
                (ran.stdout.len(), ran.truncated, ran.timed_out, ran.signal),
                (1000, true, false, Some("SIGKILL"))
            );
        }
    }

    // test/exec.test.js and test/exec-extra.test.js: what is left running
    #[tokio::test]
    async fn the_group_of_a_program_ends_with_it() {
        let env = env();
        // A grandchild that ignores SIGTERM and holds no stream.
        let left = "sh -c 'trap \"\" TERM; exec sleep 30' >/dev/null 2>&1 & echo $!";
        let ran = script(left, Options::new(&env)).await;
        assert_eq!((ran.exit_code, ran.cut_off), (Some(0), false));
        assert!(gone_soon(text(&ran.stdout).trim_ascii().parse().unwrap()));
        let ran = script(
            &format!("{left}; exec sleep 30"),
            Options {
                timeout: Duration::from_millis(2000),
                ..Options::new(&env)
            },
        )
        .await;
        assert!(ran.timed_out);
        assert_eq!(ran.signal, Some("SIGTERM"));
        assert!(gone_soon(text(&ran.stdout).trim_ascii().parse().unwrap()));
    }

    #[tokio::test]
    async fn a_held_output_is_left_after_the_grace() {
        let env = env();
        // Out of the group, so that nothing ends it with the program.
        let held = "set -m; sleep 20 & echo $!; echo still writing";
        let started = Instant::now();
        let ran = script(
            held,
            Options {
                grace: Duration::from_millis(200),
                ..Options::new(&env)
            },
        )
        .await;
        let mut lines = std::str::from_utf8(&ran.stdout).unwrap().lines();
        let pid: i32 = lines.next().unwrap().parse().unwrap();
        signal(pid, libc::SIGKILL).ok();
        assert_eq!(
            (ran.exit_code, ran.cut_off, lines.next()),
            (Some(0), true, Some("still writing"))
        );
        assert!(started.elapsed() >= Duration::from_millis(200) && started.elapsed() < Duration::from_secs(10));
    }

    // On a busy machine the thread can stand still over the whole grace: what waits to be read then, output or its
    // end, is read all the same. Here the thread is put to sleep, ten times, since which branch is taken is chance.
    #[tokio::test]
    async fn what_waits_after_the_grace_is_read_first() {
        let env = env();
        for turn in 0..10 {
            let options = Options {
                grace: Duration::from_millis(200),
                ..Options::new(&env)
            };
            let held_up = async {
                tokio::time::sleep(Duration::from_millis(100)).await;
                std::thread::sleep(Duration::from_millis(900));
            };
            let (ran, ()) = tokio::join!(script("(sleep 0.4; echo late) & echo now", options), held_up);
            assert_eq!(
                (ran.exit_code, ran.cut_off, text(&ran.stdout).as_str()),
                (Some(0), false, "now\nlate\n"),
                "turn {turn}"
            );
        }
    }

    // Programs left behind that never stop writing, one on each pipe, so that there is always something to read: the run
    // is left soon after the grace all the same. They end at their next write, the pipes being closed.
    #[tokio::test]
    async fn output_without_end_after_the_grace_is_left() {
        let env = env();
        let options = Options {
            grace: Duration::from_millis(200),
            max_bytes: 100,
            ..Options::new(&env)
        };
        let started = Instant::now();
        let ran = script("cat /dev/zero & cat /dev/zero >&2 & exit 0", options).await;
        assert!(ran.cut_off && ran.truncated);
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    }

    #[tokio::test]
    async fn a_time_limit_ends_a_program_that_ignores_sigterm() {
        let env = env();
        let started = Instant::now();
        let ran = script(
            "trap '' TERM; echo ready; read x",
            Options {
                timeout: Duration::from_millis(1500),
                input: None,
                terminal: false,
                ..Options::new(&env)
            },
        )
        .await;
        assert_eq!(ran.exit_code, Some(1), "read ends at once on /dev/null");
        let ran = script(
            "trap '' TERM; echo ready; while :; do sleep 1; done",
            Options {
                timeout: Duration::from_millis(1500),
                ..Options::new(&env)
            },
        )
        .await;
        assert_eq!(
            (ran.timed_out, ran.signal, text(&ran.stdout)),
            (true, Some("SIGKILL"), "ready\n".into())
        );
        assert!(started.elapsed() >= Duration::from_millis(3500) && ran.duration_ms >= 3500);
    }

    // test/exec.test.js: a grandchild of the group that holds the output open. It goes with the group, so the time limit
    // bounds the call, and no grace is waited out.
    #[tokio::test]
    async fn a_time_limit_bounds_a_run_while_a_grandchild_holds_the_output() {
        let env = env();
        let options = Options {
            timeout: Duration::from_millis(1500),
            grace: Duration::from_secs(60),
            ..Options::new(&env)
        };
        let started = Instant::now();
        let ran = script("sleep 30 & echo $!; exec sleep 30", options).await;
        assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());
        assert_eq!((ran.timed_out, ran.cut_off, ran.signal), (true, false, Some("SIGTERM")));
        assert!(gone_soon(text(&ran.stdout).trim_ascii().parse().unwrap()));
    }

    // test/exec-extra.test.js: a time limit with the streams of ksproxy.
    #[tokio::test]
    async fn a_time_limit_ends_a_program_with_inherited_streams() {
        let env = env();
        let options = Options {
            inherit: true,
            timeout: Duration::from_millis(200),
            ..Options::new(&env)
        };
        let ran = script("exec sleep 30", options).await;
        assert_eq!(
            (ran.timed_out, ran.signal, ran.spawn_error),
            (true, Some("SIGTERM"), None)
        );
    }

    // test/exec-extra.test.js: the time limit comes when nothing is left in the group, while the grace still runs for
    // a program that holds the output from outside it. The run ends, with the code of its program.
    #[tokio::test]
    async fn a_time_limit_after_the_group_is_gone_still_ends_the_run() {
        let env = env();
        let options = Options {
            timeout: Duration::from_millis(1000),
            grace: Duration::from_millis(3000),
            ..Options::new(&env)
        };
        // bash gives the job a group of its own also without a terminal, which the sh of some systems does not.
        let ran = run("/bin/bash", &["-c", "set -m; sleep 20 & echo $!"], options).await;
        let pid: i32 = text(&ran.stdout).trim_ascii().parse().unwrap();
        signal(pid, libc::SIGKILL).ok();
        assert_eq!((ran.exit_code, ran.timed_out, ran.cut_off), (Some(0), true, true));
        assert!((3000..15_000).contains(&ran.duration_ms), "{}", ran.duration_ms);
    }

    // test/exec-input.test.js: with input, a program that cannot be started is reported the same way.
    #[tokio::test]
    async fn a_program_with_input_that_cannot_start_is_reported() {
        let env = env();
        for (file, arg, said) in [
            ("/nonexistent/ksp-no-such-program", "x", Some("ENOENT")),
            ("/bin/echo", "bad\0argument", None),
        ] {
            let options = Options {
                input: Some(vec![b'x'; 4 << 20]),
                ..Options::new(&env)
            };
            let ran = run(file, &[arg], options).await;
            assert_eq!((ran.exit_code, ran.timed_out), (None, false), "{file}");
            let error = ran.spawn_error.expect("a spawn error");
            assert!(said.is_none_or(|said| error.ends_with(said)), "{error}");
        }
    }

    #[tokio::test]
    async fn a_program_that_cannot_start_is_reported() {
        let env = env();
        for (inherit, terminal) in [(false, false), (true, false), (false, true)] {
            let mut spawned = false;
            let options = Options {
                inherit,
                terminal,
                on_spawn: Some(Box::new(|_| spawned = true)),
                ..Options::new(&env)
            };
            let ran = run("/nonexistent/ksp-no-such-program", &[], options).await;
            assert_eq!(
                ran.spawn_error.as_deref(),
                Some("spawn /nonexistent/ksp-no-such-program ENOENT")
            );
            assert_eq!(ran.exit_code, None);
            assert!(!spawned);
        }
        let ran = run("/bin/echo", &["bad\0argument"], Options::new(&env)).await;
        assert!(ran.spawn_error.is_some() && ran.stdout.is_empty() && !ran.timed_out);
    }

    #[tokio::test]
    async fn on_spawn_gets_the_pid_in_every_mode() {
        let env = env();
        for (inherit, terminal) in [(false, false), (true, false), (false, true)] {
            let mut pid = 0;
            let options = Options {
                inherit,
                terminal,
                on_spawn: Some(Box::new(|p| pid = p)),
                ..Options::new(&env)
            };
            let ran = script(if inherit { "exit 0" } else { "printf $$" }, options).await;
            assert_eq!(ran.exit_code, Some(0));
            assert!(pid > 0);
            if !inherit {
                assert_eq!(text(&ran.stdout), pid.to_string());
            }
        }
    }

    // test/exec-input.test.js
    #[tokio::test]
    async fn input_is_written_whole_to_a_pipe() {
        let env = env();
        let large = "insert 'é中😀';\n".repeat(200_000).into_bytes();
        let ran = script(
            "cat",
            Options {
                input: Some(large.clone()),
                max_bytes: 8 << 20,
                ..Options::new(&env)
            },
        )
        .await;
        assert_eq!(ran.exit_code, Some(0));
        assert_eq!(ran.stdout, large);
        let ran = script(
            "cat; echo end",
            Options {
                input: Some(Vec::new()),
                ..Options::new(&env)
            },
        )
        .await;
        assert_eq!(text(&ran.stdout), "end\n");
        let ran = script("cat; echo end", Options::new(&env)).await;
        assert_eq!(text(&ran.stdout), "end\n", "without input it is /dev/null");
        let ran = script(
            "echo left unread; exit 4",
            Options {
                input: Some(vec![b'x'; 4 << 20]),
                ..Options::new(&env)
            },
        )
        .await;
        assert_eq!(
            (ran.spawn_error, ran.exit_code, text(&ran.stdout)),
            (None, Some(4), "left unread\n".into())
        );
        let ran = script(
            "exit 5",
            Options {
                inherit: true,
                input: Some(b"x".to_vec()),
                ..Options::new(&env)
            },
        )
        .await;
        assert_eq!(ran.exit_code, Some(5));
    }

    // test/exec-terminal.test.js
    #[tokio::test]
    async fn with_terminal_the_program_shares_the_group_and_the_streams() {
        let env = env();
        let show = "ps -o pgid= -p $$; readlink /proc/$$/fd/2; echo asked >&2";
        let ran = script(
            show,
            Options {
                terminal: true,
                inherit: true,
                input: Some(b"x".to_vec()),
                ..Options::new(&env)
            },
        )
        .await;
        assert_eq!((ran.exit_code, ran.stderr.len(), ran.stderr_bytes), (Some(0), 0, 0));
        // SAFETY: getpgrp only gives a number.
        let group = unsafe { libc::getpgrp() }.to_string();
        let own = text(&ran.stdout);
        let mut lines = own.lines();
        assert_eq!(lines.next().map(str::trim_ascii), Some(group.as_str()));
        if cfg!(target_os = "linux") {
            assert_eq!(lines.next(), std::fs::read_link("/proc/self/fd/2").unwrap().to_str());
        }
        let ran = script(show, Options::new(&env)).await;
        assert_ne!(
            text(&ran.stdout).lines().next().map(str::trim_ascii),
            Some(group.as_str())
        );
        assert_eq!(text(&ran.stderr), "asked\n");
        let bytes = run(
            "/usr/bin/printf",
            &["a\\000\\377\\376\\r\\n"],
            Options {
                terminal: true,
                ..Options::new(&env)
            },
        )
        .await;
        assert_eq!(bytes.stdout, b"a\0\xff\xfe\r\n");
        let ran = script(
            "exec sleep 30",
            Options {
                terminal: true,
                timeout: Duration::from_millis(200),
                ..Options::new(&env)
            },
        )
        .await;
        assert_eq!((ran.timed_out, ran.signal), (true, Some("SIGTERM")));
    }

    #[tokio::test]
    async fn a_stop_kills_the_program_before_or_during_the_run() {
        let env = env();
        for already in [false, true] {
            for terminal in [false, true] {
                let (stop, signal) = watch::channel(already);
                let options = Options {
                    terminal,
                    stop: Some(signal),
                    ..Options::new(&env)
                };
                let later = async {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    stop.send(true).ok();
                };
                let (ran, ()) = tokio::join!(script("exec sleep 30", options), later);
                assert_eq!(
                    (ran.signal, ran.timed_out),
                    (Some("SIGKILL"), false),
                    "{already} {terminal}"
                );
            }
        }
    }

    #[tokio::test]
    async fn tree_takes_what_is_below_the_program() {
        let env = env();
        let below = "sleep 30 >/dev/null 2>&1 & echo $!; wait";
        let options = Options {
            terminal: true,
            tree: true,
            timeout: Duration::from_millis(2000),
            ..Options::new(&env)
        };
        let ran = script(below, options).await;
        assert!(ran.timed_out);
        assert!(gone_soon(text(&ran.stdout).trim_ascii().parse().unwrap()));
    }

    #[tokio::test]
    async fn standard_error_goes_to_a_file() {
        let env = env();
        let file = std::env::temp_dir().join(format!("ksp-exec-{}-err", tmp_names::tag()));
        std::fs::write(&file, "before ").unwrap();
        let file = file.to_str().unwrap();
        let ran = script(
            "echo said >&2",
            Options {
                inherit: true,
                stderr_file: Some(file),
                ..Options::new(&env)
            },
        )
        .await;
        assert_eq!(ran.exit_code, Some(0));
        assert_eq!(std::fs::read_to_string(file).unwrap(), "before said\n");
        let ran = script(
            "exit 0",
            Options {
                inherit: true,
                stderr_file: Some("/nonexistent/f"),
                ..Options::new(&env)
            },
        )
        .await;
        assert_eq!(
            ran.spawn_error.as_deref(),
            Some("ENOENT: no such file or directory, open '/nonexistent/f'")
        );
    }

    #[tokio::test]
    async fn a_run_that_is_dropped_leaves_nothing() {
        let env = env();
        let file = std::env::temp_dir().join(format!("ksp-exec-{}-pid", tmp_names::tag()));
        let line = format!("echo $$ > {}; exec sleep 30", file.display());
        let dropped = tokio::time::timeout(Duration::from_millis(2000), script(&line, Options::new(&env))).await;
        assert!(dropped.is_err());
        assert!(gone_soon(
            std::fs::read_to_string(&file).unwrap().trim_ascii().parse().unwrap()
        ));
    }

    #[test]
    fn every_program_gets_this_environment_alone() {
        let env = Env::from([("ONLY".into(), "1".into()), ("NUL\0".into(), "x".into())]).with_state_folder("/t");
        let out = command("/usr/bin/env", &env).output().unwrap();
        assert_eq!(text(&out.stdout), "ONLY=1\n");
    }

    #[test]
    fn run_sync_waits_for_late_output_until_the_time_limit() {
        let env = env();
        assert_eq!(
            sh("(sleep 0.4; echo late) & echo now", &env, 3000),
            Some((Some(0), b"now\nlate\n".to_vec()))
        );
    }

    #[tokio::test]
    async fn the_debug_form_of_a_run_holds_no_output() {
        let env = env();
        let ran = script(
            "printf s3cret; printf t0ken >&2",
            Options {
                tail_bytes: 3,
                ..Options::new(&env)
            },
        )
        .await;
        let shown = format!("{ran:?}");
        assert!(
            shown.contains("stdout: 6 bytes") && shown.contains("stderr: 5 bytes"),
            "{shown}"
        );
        for secret in ["s3cret", "t0ken", "115, 51", "ret"] {
            assert!(!shown.contains(secret), "{shown}");
        }
    }

    // A run that is given up because the runtime goes (a return from `main`, a panic) still ends what it started.
    #[test]
    fn a_run_that_the_runtime_drops_leaves_nothing_below_it() {
        for round in 0..8 {
            let env = env();
            let file = std::env::temp_dir().join(format!("ksp-exec-{}-below-{round}", tmp_names::tag()));
            std::fs::remove_file(&file).ok();
            let line = format!("sleep 25 >/dev/null 2>&1 & echo $! > {}; wait", file.display());
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.spawn(async move {
                script(
                    &line,
                    Options {
                        terminal: true,
                        tree: true,
                        ..Options::new(&env)
                    },
                )
                .await;
            });
            let below = (0..500)
                .find_map(|_| {
                    std::thread::sleep(Duration::from_millis(10));
                    std::fs::read_to_string(&file).ok()?.trim_ascii().parse::<i32>().ok()
                })
                .unwrap();
            drop(runtime);
            let gone = gone_soon(below);
            signal(below, libc::SIGKILL).ok();
            assert!(gone, "round {round}");
        }
    }
    // The descriptors that a program sees, as `ls /dev/fd` lists them: its own one for the folder is among them.
    fn descriptors_of_a_program() -> Vec<String> {
        let mut ls = command("/bin/ls", &Env::new());
        // On macOS `command` has asked for it.
        if !cfg!(target_os = "macos") {
            standard_only(&mut ls);
        }
        let out = ls.arg("/dev/fd").stdin(Stdio::null()).output().unwrap();
        String::from_utf8_lossy(&out.stdout).lines().map(Into::into).collect()
    }

    #[test]
    fn a_program_gets_no_descriptor_but_the_standard_ones() {
        let (from, _to) = std::io::pipe().unwrap();
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: getrlimit writes the two numbers.
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) }, 0);
        // Far above what `ls` opens, and below a low limit of open files.
        let floor = i32::try_from(limit.rlim_cur.saturating_sub(56).min(700)).expect("a number");
        // SAFETY: F_DUPFD makes a second descriptor of an open one, at `floor` or above, without close-on-exec.
        let kept = unsafe { libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(&from), libc::F_DUPFD, floor) };
        assert!(floor > 100 && kept >= floor, "{kept} {floor}");
        let seen = descriptors_of_a_program();
        // SAFETY: the descriptor was made above and nothing else holds it.
        unsafe { libc::close(kept) };
        assert!(!seen.contains(&kept.to_string()), "{seen:?}");
        assert!(
            ["0", "1", "2"].iter().all(|fd| seen.iter().any(|one| one == fd)),
            "{seen:?}"
        );
    }

    // Without the marks this fails on macOS alone, where a pipe of another thread can be open and not yet marked.
    #[test]
    fn a_program_that_starts_while_pipes_are_made_sees_only_its_own() {
        let alone = descriptors_of_a_program();
        let over = std::sync::atomic::AtomicBool::new(false);
        let load = std::sync::atomic::Ordering::Relaxed;
        std::thread::scope(|threads| {
            for _ in 0..4 {
                threads.spawn(|| {
                    while !over.load(load) {
                        drop(std::io::pipe().unwrap());
                    }
                });
            }
            let starts: Vec<_> = (0..4)
                .map(|_| threads.spawn(|| (0..50).map(|_| descriptors_of_a_program()).collect::<Vec<_>>()))
                .collect();
            let seen: Vec<_> = starts.into_iter().map(std::thread::ScopedJoinHandle::join).collect();
            over.store(true, load);
            for one in seen.into_iter().flat_map(Result::unwrap) {
                assert_eq!(one, alone);
            }
        });
    }

    // A program that became another user, as under sudo, refuses the signals of ksproxy. The refusal is made here, as an
    // ordinary user can start no such program; the real one is in the test below.
    #[tokio::test]
    async fn a_run_ends_when_its_program_refuses_the_signal() {
        let env = env();
        for way in ["time limit", "stop", "output limit"] {
            for (terminal, another_member) in [(false, false), (true, false), (false, true)] {
                let (stop, told) = watch::channel(way == "stop");
                let mut pid = 0;
                let options = Options {
                    terminal,
                    timeout: Duration::from_millis(if way == "time limit" { 200 } else { 30_000 }),
                    stop: Some(told),
                    max_bytes: 3,
                    stop_at_limit: way == "output limit",
                    on_spawn: Some(Box::new(|p| pid = p)),
                    ..Options::new(&env)
                };
                let refused = if another_member { &LEADER_REFUSED } else { &REFUSED };
                refused.set(true);
                let started = Instant::now();
                let ran = script("echo ready; exec sleep 20", options).await;
                refused.set(false);
                signal(i32::try_from(pid).unwrap(), libc::SIGKILL).ok();
                drop(stop);
                assert!(started.elapsed() < Duration::from_secs(10), "{way} {terminal}");
                if another_member {
                    assert!(started.elapsed() >= END_WAIT, "{way}: it had a moment to end");
                }
                assert_eq!(ran.spawn_error.as_deref(), Some("kill EPERM"), "{way} {terminal}");
                assert_eq!((ran.exit_code, ran.signal, ran.cut_off), (None, None, false));
                assert_eq!(ran.timed_out, way == "time limit");
                assert!(
                    ran.stdout.is_empty() && ran.stderr.is_empty(),
                    "as Node, which keeps none"
                );
            }
        }
    }

    // As `sudo -u` back to the own user: the group takes the signal, and the program, which refuses it, ends by itself
    // a moment after its helper. It has its own code and output.
    #[tokio::test]
    async fn a_program_that_refuses_the_signal_has_a_moment_to_end() {
        let env = env();
        // The way, the time limit, and how long the program runs.
        for (way, limit, runs) in [
            ("time limit", 300, "0.4"),
            ("time limit, ends after the kill", 100, "2.35"),
            ("stop", 30_000, "0.1"),
            ("output limit", 30_000, "0.1"),
        ] {
            let (stop, told) = watch::channel(way == "stop");
            let options = Options {
                timeout: Duration::from_millis(limit),
                stop: Some(told),
                max_bytes: if way == "output limit" { 3 } else { 100 },
                stop_at_limit: way == "output limit",
                ..Options::new(&env)
            };
            LEADER_REFUSED.set(true);
            // More output after a while, which asks for the signal again.
            let line = format!("echo ready; sleep {runs}; echo more; exit 5");
            let ran = script(&line, options).await;
            LEADER_REFUSED.set(false);
            drop(stop);
            assert_eq!(ran.spawn_error, None, "{way}");
            assert_eq!(ran.exit_code, Some(5), "{way}");
            assert_eq!(ran.stdout_bytes, 11, "{way}");
            assert_eq!(ran.timed_out, way.starts_with("time limit"), "{way}");
        }
    }

    // Each further signal leaves the moment as it is: a program that writes on is asked for again and again.
    #[tokio::test]
    async fn the_moment_of_a_program_that_writes_on_is_not_set_anew() {
        let env = env();
        let options = Options {
            timeout: Duration::from_millis(30_000),
            max_bytes: 3,
            stop_at_limit: true,
            ..Options::new(&env)
        };
        LEADER_REFUSED.set(true);
        let run = script("while :; do echo more; sleep 0.05; done", options);
        // A run whose moment is set anew never ends.
        let ran = tokio::time::timeout(Duration::from_secs(10), run)
            .await
            .expect("over in its moment");
        LEADER_REFUSED.set(false);
        assert_eq!(ran.spawn_error.as_deref(), Some("kill EPERM"));
    }

    // The group took the first kill, and by the next signal no other member is left to take it: the moment still runs.
    #[tokio::test]
    async fn a_later_refusal_of_the_group_does_not_cut_the_moment_short() {
        let env = env();
        let (stop, told) = watch::channel(true);
        let options = Options {
            timeout: Duration::from_millis(200),
            stop: Some(told),
            ..Options::new(&env)
        };
        LEADER_REFUSED.set(true);
        let (ran, ()) = tokio::join!(script("sleep 0.5; exit 5", options), async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            LEADER_REFUSED.set(false);
            REFUSED.set(true);
        });
        REFUSED.set(false);
        drop(stop);
        assert_eq!((ran.spawn_error, ran.exit_code, ran.timed_out), (None, Some(5), true));
    }

    // A program that ended within its moment has its own end, however long what it left holds the output.
    #[tokio::test]
    async fn a_program_that_ended_in_its_moment_is_not_given_up() {
        let env = env();
        let (stop, told) = watch::channel(true);
        let options = Options {
            grace: Duration::from_millis(2000),
            stop: Some(told),
            ..Options::new(&env)
        };
        LEADER_REFUSED.set(true);
        let ran = script("sleep 60 & sleep 0.3; exit 5", options).await;
        LEADER_REFUSED.set(false);
        drop(stop);
        assert_eq!((ran.spawn_error, ran.exit_code, ran.cut_off), (None, Some(5), true));
    }

    // A program that ends by itself about when its time is up: it has its own end, never a refusal.
    #[tokio::test]
    async fn a_program_that_ends_at_its_time_limit_refuses_nothing() {
        let env = std::sync::Arc::new(env());
        for turn in 0..10u64 {
            let mut runs = tokio::task::JoinSet::new();
            for n in 0..20u64 {
                let env = env.clone();
                let timeout = Duration::from_millis(40 + (turn * 20 + n) % 40);
                runs.spawn(async move {
                    run(
                        "/bin/sleep",
                        &["0.05"],
                        Options {
                            timeout,
                            ..Options::new(&env)
                        },
                    )
                    .await
                });
            }
            for ran in runs.join_all().await {
                assert_eq!(ran.spawn_error, None, "{ran:?}");
                assert!(ran.exit_code == Some(0) || ran.signal == Some("SIGTERM"), "{ran:?}");
            }
        }
    }

    // The same with a real program of another user, run by hand: KSP_TEST_OTHER_USER is a program that becomes another
    // user and then sleeps for some seconds, as CASES.md says.
    #[tokio::test]
    #[ignore = "needs a program that becomes another user"]
    async fn a_run_ends_at_its_time_limit_when_the_program_became_another_user() {
        let program = std::env::var("KSP_TEST_OTHER_USER").expect("KSP_TEST_OTHER_USER");
        let env = env();
        let options = Options {
            timeout: Duration::from_secs(1),
            ..Options::new(&env)
        };
        let started = Instant::now();
        let ran = run(&program, &[], options).await;
        println!("{:?} after {:?}", ran.spawn_error, started.elapsed());
        assert!(started.elapsed() < Duration::from_secs(6));
        assert_eq!(ran.spawn_error.as_deref(), Some("kill EPERM"));
    }
}
