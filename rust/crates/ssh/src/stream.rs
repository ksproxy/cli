//! One stream of a tunnel (`openStream` of src/kinds/engines/tunnel.js): one ssh as a stream both ways.

use ksp_base::js::{self, error_code};
use ksp_base::session::{kill_again, signal_group};
use ksp_base::started::{self, Noted, Program};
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
}

struct Shared {
    state: Mutex<State>,
    /// The ssh is asked to go: it is killed when it did not after `EXIT_GRACE`.
    leaving: watch::Sender<bool>,
    gone: watch::Sender<bool>,
    closed: watch::Sender<bool>,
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

    fn kill(&self) {
        let group = kill_group(&mut self.state());
        kill_rest(group);
    }

    fn destroy(&self) {
        let mut state = self.state();
        if std::mem::replace(&mut state.destroyed, true) {
            return;
        }
        let mut group = None;
        if state.output_ended && !state.gone {
            self.leave(&mut state);
        } else {
            // Its user went away.
            group = kill_group(&mut state);
        }
        if let Some(writer) = state.writer.take() {
            writer.wake();
        }
        self.settle(&mut state);
        drop(state);
        kill_rest(group);
    }
}

/// SIGKILL to the group of an ssh that is not gone yet: with the lock of the state its number is surely still taken.
/// Gives the group when the signal reached it, for `kill_rest`.
fn kill_group(state: &mut State) -> Option<i32> {
    let group = state.pid.filter(|_| !state.gone)?;
    state.killed = true;
    signal_group(group, libc::SIGKILL).ok().map(|()| group)
}

/// Ends what the first signal missed. It can take a few ms on macOS, so the lock of the state is free by then.
fn kill_rest(group: Option<i32>) {
    if let Some(group) = group {
        kill_again(&[group]);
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
struct Watched {
    shared: Arc<Shared>,
    listed: Option<Noted>,
}

impl Drop for Watched {
    fn drop(&mut self) {
        self.shared.kill();
        if let Some(listed) = self.listed.take() {
            listed.forget();
        }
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
    let child = tokio::process::Command::from(command).spawn().map_err(|error| {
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
        });
        shared.settle(&mut shared.state());
        let watched = Watched {
            shared: shared.clone(),
            listed,
        };
        if let Some((child, stderr)) = running {
            tokio::spawn(watch_over(child, stderr, watched));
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
    pub(crate) async fn broken(&self) {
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

async fn watch_over(mut child: Child, stderr: ChildStderr, mut watched: Watched) {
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
    let mut waiting = std::pin::pin!(child.wait());
    let ended = std::future::poll_fn(|cx| {
        // The wait takes the number from the ssh: under the lock, so that no signal is sent in between.
        let mut state = shared.state();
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
