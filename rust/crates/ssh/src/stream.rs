//! One stream of a tunnel (`openStream` of src/kinds/engines/tunnel.js): one ssh as a stream both ways.

use crate::repeat::{self, Repeats};
use ksp_base::js::{self, error_code};
use ksp_base::started::{self, Noted, Program};
use ksp_base::traits::{Boxed, RouteStream, StreamEnd};
use ksp_base::{Env, exec, paths};
use std::io;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::pin::Pin;
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker, ready};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::watch;

/// The most bytes that are kept of the standard error of a stream.
pub const STDERR_CAP: usize = 4096;
/// After its output ended, an ssh is given this long to exit by itself before it is killed.
const EXIT_GRACE: Duration = Duration::from_millis(1000);

/// A place among the sessions that may be open at once: given back when it is dropped.
pub(crate) struct Place(Vec<Arc<AtomicUsize>>);

impl Place {
    pub(crate) fn take(counts: &[&Arc<AtomicUsize>]) -> Place {
        let counts: Vec<_> = counts.iter().map(|count| (*count).clone()).collect();
        for count in &counts {
            count.fetch_add(1, Ordering::SeqCst);
        }
        Place(counts)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        for count in &self.0 {
            count.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

struct State {
    /// The ssh, which leads a group of its own.
    pid: Option<i32>,
    stdin: Option<ChildStdin>,
    input_ended: bool,
    output_ended: bool,
    destroyed: bool,
    /// Killed by the stream itself: that is no failure.
    killed: bool,
    /// The ssh was waited for: until then its number is taken, so its group can be signalled.
    gone: bool,
    reason: Option<String>,
    place: Option<Place>,
    writer: Option<Waker>,
    /// Signals whose repeats are not done yet: the ssh is not waited for before.
    repeating: usize,
    waiter: Option<Waker>,
}

struct Shared {
    state: Mutex<State>,
    /// The ssh is asked to go: it is killed when it did not after `EXIT_GRACE`.
    leaving: watch::Sender<bool>,
    gone: watch::Sender<bool>,
    closed: watch::Sender<bool>,
    repeats: Option<&'static Repeats>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What follows from the state: a stream whose two sides ended closes itself, as does one whose ssh failed. The
    /// place is free once the stream is closed, which is never before the ssh is gone.
    fn settle(&self, state: &mut State) {
        let ended = state.output_ended && (state.input_ended || state.reason.is_some());
        if !state.gone {
            if ended {
                self.leave(state);
            }
        } else if ended || state.destroyed {
            state.place = None;
            self.closed.send_replace(true);
        }
    }

    /// The end of its input lets an ssh that is ending go at once, before the time is up.
    fn leave(&self, state: &mut State) {
        state.stdin = None;
        self.leaving.send_replace(true);
    }

    /// SIGKILL to the group of an ssh that is not gone yet: with the lock of the state its number is surely still
    /// taken. Gives the group when the signal has to be repeated.
    fn kill_group(&self, state: &mut State) -> Option<i32> {
        let group = state.pid.filter(|_| !state.gone)?;
        state.killed = true;
        self.repeats.map_or(repeat::kill_group as _, |repeats| repeats.first)(group).ok()?;
        self.repeats?;
        state.repeating += 1;
        Some(group)
    }

    /// Has the signal repeated, away from this worker. The lock of the state is free by then.
    fn repeat(self: &Arc<Self>, group: Option<i32>) {
        if let Some((group, repeats)) = group.zip(self.repeats) {
            let shared = self.clone();
            repeats.add(group, move || shared.repeated());
        }
    }

    fn repeated(&self) {
        let mut state = self.state();
        state.repeating -= 1;
        if let Some(waiter) = state.waiter.take() {
            waiter.wake();
        }
    }

    fn kill(self: &Arc<Self>) {
        let group = self.kill_group(&mut self.state());
        self.repeat(group);
    }

    fn destroy(self: &Arc<Self>) {
        let mut state = self.state();
        if std::mem::replace(&mut state.destroyed, true) {
            return;
        }
        let mut group = None;
        if state.output_ended && !state.gone {
            self.leave(&mut state);
        } else {
            // Its user went away.
            group = self.kill_group(&mut state);
        }
        if let Some(writer) = state.writer.take() {
            writer.wake();
        }
        self.settle(&mut state);
        drop(state);
        self.repeat(group);
    }
}

/// One ssh as a stream: what is written goes to its standard input, what it prints comes out, and the end of each side
/// is passed on (half close). Its standard error is read all the time, so that it is never blocked. After an ssh that
/// ended well, what is written is dropped; after one that failed, a read past the end of its output and a write give the
/// reason. A stream that is dropped kills the ssh at once when its output is still open, else after `EXIT_GRACE`.
pub struct TunnelStream {
    stdout: Option<ChildStdout>,
    shared: Arc<Shared>,
}

/// What the owner of a tunnel keeps of a stream that it gave away.
#[derive(Clone)]
pub struct StreamHandle(Arc<Shared>);

/// The end of the watch over an ssh, also of one that is given up with its runtime.
///
/// It owns the ssh, so that the ssh is let go last: tokio waits for a child that is dropped, and its number is free then.
struct Watched {
    child: Child,
    shared: Arc<Shared>,
    listed: Option<Noted>,
}

impl Drop for Watched {
    fn drop(&mut self) {
        let shared = &self.shared;
        let group = {
            let mut state = shared.state();
            if state.gone {
                // The usual end: `watch_over` told it.
                return;
            }
            shared.kill_group(&mut state)
        };
        // The runtime is going, and with it the ssh that nobody waits for: the repeats come before that, and here. An
        // earlier signal can still wait for its own, also when this one found nothing: macOS refuses it for a group of
        // which only the dead ssh is left.
        if let Some((group, repeats)) = group.zip(shared.repeats) {
            let shared = shared.clone();
            repeats.wait(group, move || shared.repeated());
        }
        loop {
            if let Some(repeats) = shared.repeats {
                repeats.here();
            }
            let mut state = shared.state();
            if state.repeating == 0 {
                // Under the same lock: from now on nothing is sent to the number, which is free after this.
                state.gone = true;
                break;
            }
            drop(state);
            // Another thread has begun with it, and ends soon.
            std::thread::sleep(Duration::from_millis(1));
        }
        if let Some(listed) = self.listed.take() {
            listed.forget();
        }
        let mut state = shared.state();
        // Whoever still reads or writes is told, and never takes what came so far for a whole answer.
        state.destroyed = true;
        state.stdin = None;
        if let Some(writer) = state.writer.take() {
            writer.wake();
        }
        shared.gone.send_replace(true);
        shared.settle(&mut state);
    }
}

fn started_ssh(args: &[String], env: &Env) -> Result<(Child, Noted), String> {
    let program = paths::ssh_bin(env);
    let mut command = exec::command(&program, &exec::minimal_env(env, &Env::new(), true));
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // As `detached: true` of Node: a session of its own, without the terminal of the owner, and so a group of its own.
    // SAFETY: the closure runs in the child before exec and only calls setsid, which is safe there.
    unsafe {
        command.pre_exec(|| match libc::setsid() {
            -1 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    let starting = started::starting().ok_or_else(|| format!("spawn {program}: ksproxy is ending"))?;
    let child = started::spawn_alone(|| tokio::process::Command::from(command).spawn()).map_err(|error| {
        let why = error_code(&error).map_or_else(|| error.to_string(), Into::into);
        format!("spawn {program} {why}")
    })?;
    let listed = Program {
        program: &program,
        group: true,
        started_at: None,
        socket: None,
    };
    let listed = starting.noted(child.id(), &listed);
    Ok((child, listed))
}

impl TunnelStream {
    /// Starts one ssh. One that cannot be started gives a stream that failed: `spawn ssh ENOENT`.
    pub fn open(args: &[String], env: &Env) -> TunnelStream {
        Self::with_place(args, env, None)
    }

    pub(crate) fn with_place(args: &[String], env: &Env, place: Option<Place>) -> TunnelStream {
        Self::start(args, env, place, repeat::of_this_system())
    }

    fn start(args: &[String], env: &Env, place: Option<Place>, repeats: Option<&'static Repeats>) -> TunnelStream {
        let (child, listed, reason) = match started_ssh(args, env) {
            Ok((child, listed)) => (Some(child), Some(listed), None),
            Err(why) => (None, None, Some(why)),
        };
        let failed = reason.is_some();
        let mut state = State {
            pid: child
                .as_ref()
                .and_then(Child::id)
                .and_then(|pid| i32::try_from(pid).ok()),
            stdin: None,
            input_ended: false,
            output_ended: failed,
            destroyed: false,
            killed: false,
            gone: failed,
            reason,
            place,
            writer: None,
            repeating: 0,
            waiter: None,
        };
        let mut stdout = None;
        let mut running = None;
        if let Some(mut child) = child {
            state.stdin = child.stdin.take();
            stdout = child.stdout.take();
            running = child.stderr.take().map(|stderr| (child, stderr));
        }
        let shared = Arc::new(Shared {
            state: Mutex::new(state),
            leaving: watch::channel(false).0,
            gone: watch::channel(failed).0,
            closed: watch::channel(false).0,
            repeats,
        });
        shared.settle(&mut shared.state());
        if let Some((child, stderr)) = running {
            let watched = Watched {
                child,
                shared: shared.clone(),
                listed,
            };
            tokio::spawn(watch_over(stderr, watched));
        }
        TunnelStream { stdout, shared }
    }

    pub fn handle(&self) -> StreamHandle {
        StreamHandle(self.shared.clone())
    }
}

impl Drop for TunnelStream {
    fn drop(&mut self) {
        self.shared.destroy();
    }
}

impl StreamHandle {
    /// Ends the stream, whoever has it: its ssh is killed at once when its output is still open, else after
    /// `EXIT_GRACE`. A read or a write then fails, so that what came so far is never taken for a whole answer.
    pub fn destroy(&self) {
        self.0.destroy();
    }

    /// Waits until the ssh is gone, and gives why it failed; None for one that ended well or that the stream killed.
    pub async fn exited(&self) -> Option<String> {
        // The sender is here as well.
        self.0.gone.subscribe().wait_for(|gone| *gone).await.ok();
        self.0.state().reason.clone()
    }

    /// Waits until the stream is closed: its ssh is gone, and it was dropped, it failed or both its sides ended.
    pub async fn closed(&self) {
        self.0.closed.subscribe().wait_for(|closed| *closed).await.ok();
    }

    /// Waits until the stream is closed by a failure or by `destroy`; for ever when both its sides ended.
    pub async fn broken(&self) {
        self.closed().await;
        let whole = {
            let state = self.0.state();
            state.reason.is_none() && !state.destroyed
        };
        if whole {
            std::future::pending::<()>().await;
        }
    }
}

impl StreamEnd for StreamHandle {
    fn destroy(&self) {
        self.destroy();
    }

    fn exited(&self) -> Boxed<'_, Option<String>> {
        Box::pin(self.exited())
    }

    fn closed(&self) -> Boxed<'_, ()> {
        Box::pin(self.closed())
    }

    fn broken(&self) -> Boxed<'_, ()> {
        Box::pin(self.broken())
    }
}

impl RouteStream for TunnelStream {
    fn handle(&self) -> Arc<dyn StreamEnd> {
        Arc::new(self.handle())
    }
}

/// The first bytes of the standard error, all of which is read.
async fn first_bytes(mut stderr: ChildStderr) -> Vec<u8> {
    let (mut kept, mut chunk) = (Vec::new(), vec![0u8; 8192]);
    while let Ok(size @ 1..) = stderr.read(&mut chunk).await {
        let room = STDERR_CAP.saturating_sub(kept.len()).min(size);
        kept.extend_from_slice(chunk.get(..room).unwrap_or_default());
    }
    kept
}

/// Why an ssh failed: what it wrote, else how it ended.
fn failure(status: io::Result<ExitStatus>, wrote: &[u8]) -> Option<String> {
    let status = match status {
        Ok(status) => status,
        Err(error) => return Some(error.to_string()),
    };
    if status.success() {
        return None;
    }
    let wrote = String::from_utf8_lossy(wrote);
    let text = js::trim(&wrote);
    if !text.is_empty() {
        return Some(text.into());
    }
    Some(match (status.code(), status.signal()) {
        (Some(code), _) => format!("ssh exited with code {code}"),
        (None, signal) => {
            let signal = signal.unwrap_or_default();
            let name = exec::signal_name(signal).map_or_else(|| signal.to_string(), str::to_owned);
            format!("ssh ended with signal {name}")
        }
    })
}

async fn watch_over(stderr: ChildStderr, mut watched: Watched) {
    let shared = watched.shared.clone();
    let mut leaving = shared.leaving.subscribe();
    let mut kill_late = std::pin::pin!(async {
        leaving.wait_for(|leaving| *leaving).await.ok();
        tokio::time::sleep(EXIT_GRACE).await;
        shared.kill();
        std::future::pending::<()>().await;
    });
    // Its standard error ends with the last program that has it, so the ssh is waited for after that.
    let wrote = tokio::select! {
        wrote = first_bytes(stderr) => wrote,
        () = &mut kill_late => return,
    };
    let mut waiting = std::pin::pin!(watched.child.wait());
    let ended = std::future::poll_fn(|cx| {
        // The wait takes the number from the ssh: under the lock, so that no signal is sent in between.
        let mut state = shared.state();
        if state.repeating > 0 {
            state.waiter = Some(cx.waker().clone());
            return Poll::Pending;
        }
        let status = ready!(waiting.as_mut().poll(cx));
        state.gone = true;
        state.stdin = None;
        if !state.killed {
            state.reason = failure(status, &wrote);
        }
        if let Some(writer) = state.writer.take() {
            writer.wake();
        }
        Poll::Ready(())
    });
    tokio::select! {
        () = ended => {}
        () = &mut kill_late => return,
    }
    // Before anybody hears of the end.
    if let Some(listed) = watched.listed.take() {
        listed.forget();
    }
    shared.gone.send_replace(true);
    shared.settle(&mut shared.state());
}

fn failed(why: impl Into<String>) -> Poll<io::Result<()>> {
    Poll::Ready(Err(io::Error::other(why.into())))
}

const CLOSED: &str = "the stream is closed";

impl AsyncRead for TunnelStream {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let Some(stdout) = &mut self.stdout else {
            let state = self.shared.state();
            return match &state.reason {
                Some(why) => failed(why),
                None if state.destroyed => failed(CLOSED),
                None => Poll::Ready(Ok(())),
            };
        };
        let before = buf.filled().len();
        let read = ready!(Pin::new(stdout).poll_read(cx, buf));
        let mut state = self.shared.state();
        if state.destroyed {
            buf.set_filled(before);
            return failed(CLOSED);
        }
        if read.is_err() || (buf.filled().len() == before && buf.remaining() > 0) {
            state.output_ended = true;
            self.shared.settle(&mut state);
            drop(state);
            self.stdout = None;
        }
        Poll::Ready(read)
    }
}

impl AsyncWrite for TunnelStream {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        let mut state = self.shared.state();
        if let Some(why) = &state.reason {
            return failed(why).map_ok(|()| 0);
        }
        if state.destroyed || state.input_ended {
            return failed(CLOSED).map_ok(|()| 0);
        }
        if let Some(stdin) = &mut state.stdin {
            match Pin::new(stdin).poll_write(cx, bytes) {
                Poll::Pending => {
                    state.writer = Some(cx.waker().clone());
                    return Poll::Pending;
                }
                Poll::Ready(Ok(written)) => return Poll::Ready(Ok(written)),
                // The ssh reads no more: how it ends says why.
                Poll::Ready(Err(_)) => state.stdin = None,
            }
        }
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        let mut state = self.shared.state();
        state.input_ended = true;
        state.stdin = None;
        self.shared.settle(&mut state);
        Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alone::run_alone;
    use ksp_base::session::pid_gone;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;
    use tokio::io::AsyncWriteExt;
    use tokio::runtime::Builder;

    // The tests of the repeats use a slow stand-in, as Linux repeats nothing. They take turns: it keeps its calls here.
    static TURN: Mutex<()> = Mutex::new(());
    static CALLS: Mutex<Vec<Vec<i32>>> = Mutex::new(Vec::new());
    static EARLY: AtomicBool = AtomicBool::new(false);
    /// The repeats wait, at most 5 s, while it is true.
    static HELD: AtomicBool = AtomicBool::new(false);
    /// How many calls ran at once, and the most of them.
    static AT_ONCE: AtomicUsize = AtomicUsize::new(0);
    static MOST: AtomicUsize = AtomicUsize::new(0);
    /// The milliseconds that a call takes, as they are when it begins.
    static TAKES: AtomicUsize = AtomicUsize::new(40);
    static SLOW: Repeats = Repeats::new(first, slow);
    /// How the first signal answers for a group of which only the dead leader is left, on every system: true as macOS,
    /// which refuses it, false as Linux, which takes it.
    static REFUSES: AtomicBool = AtomicBool::new(false);

    fn first(leader: i32) -> io::Result<()> {
        if REFUSES.load(Ordering::SeqCst) && has_ended(leader) {
            return Err(io::Error::from_raw_os_error(libc::EPERM));
        }
        repeat::kill_group(leader).or_else(|error| {
            let dead = error.raw_os_error() == Some(libc::EPERM) && has_ended(leader);
            if dead { Ok(()) } else { Err(error) }
        })
    }

    fn slow(groups: &[i32]) {
        let takes = Duration::from_millis(TAKES.load(Ordering::SeqCst) as u64);
        MOST.fetch_max(AT_ONCE.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        let limit = Instant::now() + Duration::from_secs(5);
        while HELD.load(Ordering::SeqCst) && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(takes);
        // The number of each is taken until its repeats are done.
        let early = groups.iter().any(|group| pid_gone(*group));
        EARLY.fetch_or(early, Ordering::SeqCst);
        CALLS.lock().unwrap().push(groups.to_vec());
        AT_ONCE.fetch_sub(1, Ordering::SeqCst);
    }

    fn calls() -> Vec<Vec<i32>> {
        CALLS.lock().unwrap().clone()
    }

    fn turn() -> MutexGuard<'static, ()> {
        let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        CALLS.lock().unwrap().clear();
        EARLY.store(false, Ordering::SeqCst);
        MOST.store(0, Ordering::SeqCst);
        REFUSES.store(false, Ordering::SeqCst);
        turn
    }

    /// `/bin/sh -c SCRIPT` in place of ssh.
    fn sh(script: &str) -> TunnelStream {
        let mut env = Env::from_process();
        env.insert("KSPROXY_SSH".into(), "/bin/sh".into());
        TunnelStream::start(&["-c".into(), script.into()], &env, None, Some(&SLOW))
    }

    fn pid(stream: &TunnelStream) -> i32 {
        stream.shared.state().pid.unwrap()
    }

    #[test]
    fn the_repeats_of_many_streams_are_few_calls_and_hold_no_worker() {
        let _turn = turn();
        let runtime = Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let streams: Vec<_> = (0..16).map(|_| sh("exec sleep 60")).collect();
            let mut pids: Vec<i32> = streams.iter().map(pid).collect();
            let handles: Vec<_> = streams.iter().map(TunnelStream::handle).collect();
            HELD.store(true, Ordering::SeqCst);
            drop(streams);
            let waited = calls().len();
            HELD.store(false, Ordering::SeqCst);
            assert_eq!(waited, 0, "the drop waited");
            handles[0].closed().await;
            assert!(
                calls().iter().flatten().any(|group| *group == pids[0]),
                "closed before its repeats"
            );
            for handle in &handles {
                handle.closed().await;
                assert_eq!(handle.exited().await, None);
            }
            assert!(calls().len() <= 2, "{:?}", calls());
            assert_eq!(MOST.load(Ordering::SeqCst), 1, "one thread is enough");
            let mut seen: Vec<i32> = calls().concat();
            seen.sort_unstable();
            pids.sort_unstable();
            assert_eq!(seen, pids);
        });
        assert!(
            !EARLY.load(Ordering::SeqCst),
            "an ssh was waited for before its repeats were done"
        );
    }

    #[test]
    fn the_kill_after_the_grace_is_repeated_too() {
        let _turn = turn();
        let runtime = Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let mut stream = sh("exec >&-; exec sleep 60");
            assert_eq!(stream.read(&mut [0; 8]).await.unwrap(), 0);
            let (pid, handle) = (pid(&stream), stream.handle());
            drop(stream);
            handle.closed().await;
            assert_eq!(calls(), [[pid]]);
        });
        assert!(!EARLY.load(Ordering::SeqCst));
    }

    // A runtime that is ending runs no new task: the repeats are done all the same before the stream is let go.
    #[test]
    fn a_runtime_that_ends_does_the_repeats_first() {
        let _turn = turn();
        // Dropped with the runtime: by a task of it, and by its own end.
        for dropped_first in [true, false] {
            CALLS.lock().unwrap().clear();
            let runtime = Builder::new_current_thread().enable_all().build().unwrap();
            let (group, handle) = runtime.block_on(async {
                let stream = sh("exec sleep 60");
                let (group, handle) = (pid(&stream), stream.handle());
                if dropped_first {
                    drop(stream);
                } else {
                    tokio::spawn(async move {
                        let _stream = stream;
                        std::future::pending::<()>().await;
                    });
                    tokio::task::yield_now().await;
                }
                (group, handle)
            });
            drop(runtime);
            assert!(calls().concat().contains(&group), "{dropped_first}");
            let state = handle.0.state();
            assert!(state.gone && state.killed, "nothing is sent to its number any more");
        }
        assert!(!EARLY.load(Ordering::SeqCst));
    }

    #[test]
    fn a_stream_that_outlives_its_runtime_signals_nothing() {
        let _turn = turn();
        let runtime = Builder::new_current_thread().enable_all().build().unwrap();
        let mut stream = Some(runtime.block_on(async { sh("exec sleep 60") }));
        let group = stream.as_ref().map(pid).unwrap();
        drop(runtime);
        assert_eq!(calls().concat(), [group]);
        drop(stream.take());
        assert_eq!(calls().concat(), [group]);
    }

    #[test]
    fn nothing_is_sent_to_the_number_of_an_ssh_that_is_gone() {
        let _turn = turn();
        let runtime = Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let stream = sh("exit 3");
            assert_eq!(
                stream.handle().exited().await.as_deref(),
                Some("ssh exited with code 3")
            );
            let shared = &stream.shared;
            assert_eq!(shared.kill_group(&mut shared.state()), None);
            assert!(!shared.state().killed && shared.state().repeating == 0);
            drop(stream);
        });
        assert_eq!(calls().len(), 0);
    }

    /// Whether the process ended: it is gone, or nobody waited for it yet.
    fn has_ended(pid: i32) -> bool {
        let env = ksp_base::session::ps_env(&Env::from_process());
        let args = ["-o", "stat=", "-p", &pid.to_string()];
        let stat = exec::run_sync("ps", &args, &env, Duration::from_secs(5)).unwrap().1;
        stat.is_empty() || stat.trim_ascii_start().starts_with(b"Z")
    }

    // Without a list of the started programs, which else would end the ssh, and as on Linux, without repeats.
    #[test]
    fn a_runtime_that_ends_ends_the_ssh_of_an_open_stream() {
        for ran in [false, true] {
            let runtime = Builder::new_current_thread().enable_all().build().unwrap();
            let stream = runtime.block_on(async {
                let mut env = Env::from_process();
                env.insert("KSPROXY_SSH".into(), "/bin/sh".into());
                let stream = TunnelStream::start(&["-c".into(), "exec sleep 60".into()], &env, None, None);
                if ran {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                stream
            });
            let ssh = pid(&stream);
            assert!(!has_ended(ssh));
            drop(runtime);
            let limit = Instant::now() + Duration::from_secs(10);
            while !has_ended(ssh) {
                assert!(Instant::now() < limit, "the ssh lives on: {ran}");
                std::thread::sleep(Duration::from_millis(10));
            }
            drop(stream);
        }
    }

    // A thread has begun with the group already: its number stays taken until that call is over.
    #[test]
    fn a_runtime_that_ends_waits_for_a_repeat_that_runs() {
        let _turn = turn();
        for refuses in [false, true] {
            CALLS.lock().unwrap().clear();
            REFUSES.store(refuses, Ordering::SeqCst);
            TAKES.store(500, Ordering::SeqCst);
            let runtime = Builder::new_current_thread().enable_all().build().unwrap();
            let group = runtime.block_on(async {
                let stream = sh("exec sleep 60");
                pid(&stream)
            });
            while AT_ONCE.load(Ordering::SeqCst) == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
            while !has_ended(group) {
                std::thread::sleep(Duration::from_millis(1));
            }
            TAKES.store(0, Ordering::SeqCst);
            drop(runtime);
            TAKES.store(40, Ordering::SeqCst);
            // A dead ssh that refuses the second signal needs no second repeat.
            let want = vec![vec![group]; if refuses { 1 } else { 2 }];
            assert_eq!(calls(), want);
            assert!(!EARLY.load(Ordering::SeqCst), "the ssh was let go during the repeat");
        }
        REFUSES.store(false, Ordering::SeqCst);
    }

    /// A task that is dropped with its runtime: when the watch over the stream is dropped already, it holds the end up
    /// until the writer was told, at most 2 s, and notes whether it was.
    struct Waits {
        stream: Arc<Mutex<Option<StreamHandle>>>,
        told: Arc<AtomicBool>,
        seen: Arc<Mutex<Vec<bool>>>,
    }

    impl Drop for Waits {
        fn drop(&mut self) {
            if !self.stream.lock().unwrap().as_ref().unwrap().0.state().gone {
                return;
            }
            let limit = Instant::now() + Duration::from_secs(2);
            while !self.told.load(Ordering::SeqCst) && Instant::now() < limit {
                std::thread::sleep(Duration::from_millis(1));
            }
            self.seen.lock().unwrap().push(self.told.load(Ordering::SeqCst));
        }
    }

    // No thread is free for the queue: what waits there is done by the end itself, and nothing comes later.
    #[test]
    fn a_runtime_that_ends_with_a_full_pool_leaves_no_repeat() {
        let _turn = turn();
        let runtime = Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let (ended, end) = std::sync::mpsc::channel();
        let pids: Vec<i32> = runtime.block_on(async {
            tokio::task::spawn_blocking(move || {
                held.recv().ok();
                ended.send(()).unwrap();
            });
            let streams: Vec<_> = (0..8).map(|_| sh("exec sleep 60")).collect();
            streams.iter().map(pid).collect()
        });
        runtime.shutdown_background();
        let done = calls();
        assert!(pids.iter().all(|pid| done.concat().contains(pid)), "{done:?}");
        assert!(done.len() <= 8 + 1, "{done:?}");
        release.send(()).unwrap();
        end.recv().unwrap();
        // The thread would take the queue now.
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(calls(), done, "a signal went to a number that is free");
        assert!(!EARLY.load(Ordering::SeqCst));
    }

    // A stream that ends by itself leaves the repeats of the others to their thread.
    #[test]
    fn a_stream_that_ends_does_no_repeat_of_another() {
        let _turn = turn();
        let runtime = Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        let (release, held) = std::sync::mpsc::channel::<()>();
        runtime.block_on(async {
            tokio::task::spawn_blocking(move || held.recv().ok());
            let (one, other) = (sh("exec sleep 60"), sh("exit 0"));
            let (dropped, handle) = (one.handle(), other.handle());
            drop(one);
            assert_eq!(handle.exited().await, None);
            // The watch over it is over by then.
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(calls().len(), 0, "the worker did it");
            release.send(()).unwrap();
            dropped.closed().await;
            assert_eq!(calls().len(), 1);
        });
    }

    // A drop in another thread while the end does its repeats: it signals once more, and that repeat waits in the queue
    // for a thread that never comes.
    #[test]
    fn a_stream_that_is_dropped_while_its_runtime_ends_leaves_no_repeat() {
        let _turn = turn();
        for refuses in [false, true] {
            CALLS.lock().unwrap().clear();
            REFUSES.store(refuses, Ordering::SeqCst);
            let runtime = Builder::new_current_thread()
                .enable_all()
                .max_blocking_threads(1)
                .build()
                .unwrap();
            let (release, held) = std::sync::mpsc::channel::<()>();
            let stream = runtime.block_on(async {
                tokio::task::spawn_blocking(move || held.recv().ok());
                sh("exec sleep 60")
            });
            let (group, runs) = (pid(&stream), runtime.handle().clone());
            let (ended, end) = std::sync::mpsc::channel();
            HELD.store(true, Ordering::SeqCst);
            std::thread::spawn(move || {
                // It drops its tasks first, and then waits for the one thread of the pool.
                drop(runtime);
                ended.send(()).unwrap();
            });
            while AT_ONCE.load(Ordering::SeqCst) == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
            while !has_ended(group) {
                std::thread::sleep(Duration::from_millis(1));
            }
            {
                let _runs = runs.enter();
                drop(stream);
            }
            HELD.store(false, Ordering::SeqCst);
            // A dead ssh that refuses the second signal needs no second repeat.
            let want = vec![vec![group]; if refuses { 1 } else { 2 }];
            let limit = Instant::now() + Duration::from_secs(5);
            while calls().len() < want.len() && Instant::now() < limit {
                std::thread::sleep(Duration::from_millis(1));
            }
            let done = calls();
            release.send(()).unwrap();
            end.recv().unwrap();
            assert_eq!(done, want, "the end waits for a repeat that nobody does");
            assert_eq!(calls(), done);
            assert!(!EARLY.load(Ordering::SeqCst));
        }
        REFUSES.store(false, Ordering::SeqCst);
    }

    // The same when the streams were dropped before and their ssh are dead: then the end itself has nothing to signal,
    // but the queue still holds their repeats.
    #[test]
    fn a_runtime_that_ends_does_the_repeats_of_a_dead_ssh() {
        let _turn = turn();
        let runtime = Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let pids: Vec<i32> = runtime.block_on(async {
            tokio::task::spawn_blocking(move || held.recv().ok());
            let streams: Vec<_> = (0..3).map(|_| sh("exec sleep 60")).collect();
            streams.iter().map(pid).collect()
        });
        while !pids.iter().all(|pid| has_ended(*pid)) {
            std::thread::sleep(Duration::from_millis(10));
        }
        REFUSES.store(true, Ordering::SeqCst);
        let (ended, end) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            runtime.shutdown_background();
            ended.send(()).unwrap();
        });
        let hangs = end.recv_timeout(Duration::from_secs(5)).is_err();
        REFUSES.store(false, Ordering::SeqCst);
        release.send(()).unwrap();
        assert!(!hangs, "the runtime hangs in its end");
        assert_eq!(calls(), [pids], "one call, by the end itself");
        assert!(!EARLY.load(Ordering::SeqCst));
    }

    // Whoever waits for the stream in another runtime hears of the end.
    #[test]
    fn a_runtime_that_ends_tells_those_who_wait() {
        let _turn = turn();
        let runtime = Builder::new_current_thread().enable_all().build().unwrap();
        // The end of the runtime itself wakes a writer too, later. tokio drops the tasks in an order of its own, by a
        // few lists: with this many on both sides of the watch, one of them goes after it.
        let (told, seen, known) = (Arc::new(AtomicBool::new(false)), Arc::default(), Arc::default());
        let wait = || {
            let waits = Waits {
                stream: Arc::clone(&known),
                told: told.clone(),
                seen: Arc::clone(&seen),
            };
            tokio::spawn(async move {
                let _waits = waits;
                std::future::pending::<()>().await;
            });
        };
        let stream = runtime.block_on(async {
            (0..16).for_each(|_| wait());
            let stream = sh("exec sleep 60");
            (0..16).for_each(|_| wait());
            stream
        });
        *known.lock().unwrap() = Some(stream.handle());
        let (handle, other, tells) = (stream.handle(), stream.handle(), told.clone());
        let (begun, begins) = std::sync::mpsc::channel();
        let waiting = std::thread::spawn(move || {
            let runtime = Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(async move {
                let limit = Duration::from_secs(5);
                let mut stream = stream;
                // A task of its own: the wake of another wait in the same task would wake it too.
                let writing = tokio::spawn(async move {
                    let wrote = stream.write_all(&[b'x'; 1 << 20]).await;
                    tells.store(true, Ordering::SeqCst);
                    wrote.map_err(|error| error.to_string())
                });
                let begin = async { begun.send(()).unwrap() };
                let all = async { tokio::join!(writing, handle.exited(), other.closed(), begin) };
                let (wrote, why, (), ()) = tokio::time::timeout(limit, all).await.expect("nobody told");
                (wrote.unwrap(), why)
            })
        });
        begins.recv().unwrap();
        // The pipe is full by then.
        std::thread::sleep(Duration::from_millis(100));
        drop(runtime);
        assert_eq!(waiting.join().unwrap(), (Err(CLOSED.into()), None));
        let seen = seen.lock().unwrap();
        assert!(
            !seen.is_empty() && seen.iter().all(|told| *told),
            "the writer was not told: {seen:?}"
        );
    }

    const LISTED: &str = "stream::tests::a_ksproxy_whose_runtime_ends_before_its_list";

    /// Run by the test below in a process of its own, which has a list.
    #[test]
    fn a_ksproxy_whose_runtime_ends_before_its_list() {
        let Ok(folder) = std::env::var("KSP_TEST_LISTED") else {
            return;
        };
        exec::at_start();
        let mut env = Env::from_process();
        env.insert("KSPROXY_STATE_DIR".into(), folder.clone());
        let _list = started::open_list(&env).unwrap();
        let listed = || std::fs::read_dir(format!("{folder}/started")).map_or(0, Iterator::count);
        let runtime = Builder::new_current_thread().enable_all().build().unwrap();
        let stream = runtime.block_on(async { sh("exec sleep 60") });
        assert_eq!(listed(), 1);
        HELD.store(true, Ordering::SeqCst);
        let ending = std::thread::spawn(move || drop(runtime));
        while AT_ONCE.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        // An end of ksproxy at this moment has to find it.
        assert_eq!(listed(), 1);
        HELD.store(false, Ordering::SeqCst);
        ending.join().unwrap();
        assert_eq!(listed(), 0);
        drop(stream);
    }

    #[test]
    fn an_ssh_stays_in_the_list_until_its_repeats_are_done() {
        run_alone(LISTED, "KSP_TEST_LISTED");
    }

    #[test]
    fn without_a_runtime_the_repeats_are_done_here() {
        let _turn = turn();
        let done = Arc::new(AtomicBool::new(false));
        let told = done.clone();
        let own = i32::try_from(std::process::id()).unwrap();
        SLOW.add(own, move || told.store(true, Ordering::SeqCst));
        assert!(done.load(Ordering::SeqCst) && calls() == [[own]]);
    }

    // On Linux nothing is repeated, and nothing costs a thread.
    #[test]
    fn only_macos_repeats() {
        assert_eq!(crate::repeat::of_this_system().is_some(), cfg!(target_os = "macos"));
    }

    #[test]
    fn an_ssh_that_failed_says_how() {
        let ended = |raw| failure(Ok(ExitStatus::from_raw(raw)), b" \n");
        assert_eq!(ended(0), None);
        assert_eq!(ended(255 << 8).as_deref(), Some("ssh exited with code 255"));
        assert_eq!(ended(libc::SIGTERM).as_deref(), Some("ssh ended with signal SIGTERM"));
        assert_eq!(ended(64).as_deref(), Some("ssh ended with signal 64"));
        assert_eq!(
            failure(Ok(ExitStatus::from_raw(256)), b"\nno route\n"),
            Some("no route".into())
        );
        assert_eq!(failure(Err(io::Error::other("lost")), b""), Some("lost".into()));
    }
}
