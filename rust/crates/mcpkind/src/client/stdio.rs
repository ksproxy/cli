//! The stdio transport: the program without a shell, in a session and process group of its own, with exactly its
//! environment. JSON lines on stdin and stdout; stderr kept in a ring.

use super::outcome::{End, Outcome};
use super::session::{Session, Write};
use super::stderr::stderr_lines;
use super::{Hidden, STOPPED, hidden_now};
use crate::activity::OnActivity;
use ksp_base::started::{self, Program};
use ksp_base::{Env, exec, js, session};
use serde_json::Value;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, watch};

const STDERR_BYTES: usize = 64 * 1024;
const STOP_STEP: Duration = Duration::from_millis(2000);
const GRACE: Duration = Duration::from_millis(500);

/// The end of what a program wrote to stderr, and the texts to hide in it.
#[derive(Clone)]
pub(crate) struct Tail {
    ring: Arc<Mutex<Vec<u8>>>,
    hidden: Hidden,
}

impl Tail {
    pub fn lines(&self, count: usize) -> Vec<String> {
        let ring = self.ring.lock().unwrap_or_else(PoisonError::into_inner).clone();
        stderr_lines(&String::from_utf8_lossy(&ring), &hidden_now(&self.hidden), count)
    }
}

/// The group of the program while the program may live.
struct Group {
    leader: i32,
    gone: AtomicBool,
}

impl Group {
    fn signal(&self, signal: i32) {
        if !self.gone.load(Ordering::SeqCst) {
            // A group that is gone already, or a program that never started.
            session::signal_group(self.leader, signal).ok();
        }
    }

    fn kill(&self) {
        if !self.gone.load(Ordering::SeqCst) {
            session::end_group(self.leader).ok();
        }
    }
}

/// A running local server.
pub(crate) struct Server {
    pub session: Arc<Session>,
    group: Arc<Group>,
    done: watch::Receiver<Option<End>>,
    closing: AtomicBool,
    pub tail: Tail,
}

// Whatever drops the client, no program stays behind.
impl Drop for Server {
    fn drop(&mut self) {
        self.group.kill();
    }
}

/// Splits what is read into lines. A line never grows past `limit` bytes: at the limit `skip` is told and the rest of
/// the line is left out up to its newline without being kept.
struct Lines {
    limit: usize,
    line: Vec<u8>,
    skipping: bool,
}

impl Lines {
    fn push(&mut self, mut chunk: &[u8], mut on_line: impl FnMut(&[u8]), mut skip: impl FnMut()) {
        loop {
            let at = chunk.iter().position(|&b| b == b'\n');
            let piece = at.map_or(chunk, |at| chunk.get(..at).unwrap_or_default());
            if !self.skipping {
                if self.line.len() + piece.len() > self.limit {
                    self.skipping = true;
                    self.line = Vec::new();
                    skip();
                } else {
                    self.line.extend_from_slice(piece);
                }
            }
            let Some(at) = at else { return };
            if !self.skipping {
                on_line(&self.line);
            }
            self.line = Vec::new();
            self.skipping = false;
            chunk = chunk.get(at + 1..).unwrap_or_default();
        }
    }
}

/// A message of a server. Many are JavaScript and cut a text in the middle of a character; JSON.stringify then writes
/// half a surrogate pair as an escape, which is read as U+FFFD, as ksproxy would write it.
pub(crate) fn message_of(text: &str) -> Result<Value, js::NotJson> {
    js::parse(text).or_else(|_| js::parse_lossy(text))
}

fn received(session: &Session, line: &[u8]) {
    let text = String::from_utf8_lossy(line);
    if js::trim(&text).is_empty() {
        return;
    }
    match message_of(&text) {
        Ok(message) => session.receive(&message, line.len()),
        Err(_) => session.fault(Outcome::NotJson),
    }
}

/// Reads a stream to its end; a failure to read ends the program, which can no longer be reached.
async fn drain(mut stream: impl AsyncRead + Unpin, group: Arc<Group>, mut take: impl FnMut(&[u8])) {
    let mut chunk = vec![0; 64 * 1024];
    loop {
        match stream.read(&mut chunk).await {
            Ok(0) => return,
            Ok(read) => take(chunk.get(..read).unwrap_or_default()),
            Err(_) => return group.kill(),
        }
        // A server that never stops writing leaves the other tasks their turn.
        tokio::task::yield_now().await;
    }
}

fn end_of(status: std::io::Result<std::process::ExitStatus>) -> End {
    let Ok(status) = status else { return End::default() };
    let signal = status
        .signal()
        .map(|number| exec::signal_name(number).map_or_else(|| number.to_string(), str::to_owned));
    End {
        code: status.code(),
        signal,
    }
}

fn spawn(argv: &[String], env: &Env, cwd: &str) -> Result<(Child, started::Noted), String> {
    let (program, args) = argv.split_first().ok_or("could not start the MCP server: no program")?;
    let mut command = exec::command(program, env);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // SAFETY: the closure runs in the child before exec and only calls setsid, which is safe there.
    unsafe {
        command.pre_exec(|| match libc::setsid() {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    let Some(starting) = started::starting() else {
        return Err(STOPPED.to_owned());
    };
    let child = Command::from(command).spawn().map_err(|error| {
        let why = js::error_code(&error).map_or_else(|| error.to_string(), |code| format!("spawn {program} {code}"));
        format!("could not start the MCP server: {why}")
    })?;
    let noted = starting.noted(
        child.id(),
        &Program {
            program,
            group: true,
            started_at: None,
            socket: None,
        },
    );
    Ok((child, noted))
}

impl Server {
    pub fn start(
        argv: &[String],
        env: &Env,
        cwd: &str,
        max_message_bytes: usize,
        hidden: Hidden,
        report: Option<OnActivity>,
    ) -> Result<Server, String> {
        let (mut child, noted) = spawn(argv, env, cwd)?;
        // A child that was just spawned and not waited for has its pid.
        let leader = child.id().and_then(|pid| i32::try_from(pid).ok()).unwrap_or(0);
        let group = Arc::new(Group {
            leader,
            gone: AtomicBool::new(false),
        });
        let (out, mut writes) = mpsc::unbounded_channel();
        let session = Session::new(out, report);
        let tail = Tail {
            ring: Arc::default(),
            hidden,
        };

        let stdin = child.stdin.take();
        let (writer_session, writer_group) = (session.clone(), group.clone());
        tokio::spawn(async move {
            let Some(mut stdin) = stdin else { return };
            while let Some(Write::Line(mut line)) = writes.recv().await {
                line.push('\n');
                let written = stdin.write_all(line.as_bytes()).await;
                writer_session.backlog.fetch_sub(line.len(), Ordering::SeqCst);
                // A broken pipe: the server exited or closed its stdin, and can no longer be reached.
                if written.is_err() {
                    return writer_group.kill();
                }
            }
        });

        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let (reader_session, reader_group) = (session.clone(), group.clone());
        let mut reader = tokio::spawn(async move {
            let Some(stdout) = stdout else { return };
            // No line is read before the first request has its place.
            reader_session.started.notified().await;
            let mut lines = Lines {
                limit: max_message_bytes,
                line: Vec::new(),
                skipping: false,
            };
            drain(stdout, reader_group, |chunk| {
                let session = &reader_session;
                lines.push(
                    chunk,
                    |line| received(session, line),
                    || session.fault(Outcome::TooLarge),
                );
            })
            .await;
        });
        let (ring, errors_group) = (tail.ring.clone(), group.clone());
        let mut errors = tokio::spawn(async move {
            let Some(stderr) = stderr else { return };
            drain(stderr, errors_group, |chunk| {
                let mut ring = ring.lock().unwrap_or_else(PoisonError::into_inner);
                ring.extend_from_slice(chunk);
                let over = ring.len().saturating_sub(STDERR_BYTES);
                ring.drain(..over);
            })
            .await;
        });

        let (finished, done) = watch::channel(None);
        let (waiter_session, waiter_group) = (session.clone(), group.clone());
        tokio::spawn(async move {
            let end = end_of(child.wait().await);
            // The end comes once the streams are read to their ends; what another program keeps open is cut off.
            let read = async { tokio::join!(&mut reader, &mut errors) };
            if tokio::time::timeout(GRACE, read).await.is_err() {
                reader.abort();
                errors.abort();
            }
            waiter_group.kill();
            waiter_group.gone.store(true, Ordering::SeqCst);
            noted.forget();
            waiter_session.end(end.clone());
            finished.send_replace(Some(end));
        });
        Ok(Server {
            session,
            group,
            done,
            closing: AtomicBool::new(false),
            tail,
        })
    }

    async fn done(&self) -> End {
        let mut done = self.done.clone();
        let end = done.wait_for(Option::is_some).await;
        end.ok().and_then(|end| end.clone()).unwrap_or_default()
    }

    /// Closes stdin; SIGTERM to the group after 2 seconds, SIGKILL after as long again. Gives the end once it is gone.
    pub async fn close(&self) -> End {
        if !self.closing.swap(true, Ordering::SeqCst) {
            self.session.close_input();
            let (group, mut done) = (self.group.clone(), self.done.clone());
            // A task of its own: a close that is dropped half way still ends the program.
            tokio::spawn(async move {
                if tokio::time::timeout(STOP_STEP, done.wait_for(Option::is_some))
                    .await
                    .is_ok()
                {
                    return;
                }
                group.signal(libc::SIGTERM);
                if tokio::time::timeout(STOP_STEP, done.wait_for(Option::is_some))
                    .await
                    .is_err()
                {
                    group.kill();
                }
            });
        }
        self.done().await
    }

    pub async fn kill(&self) {
        self.group.kill();
        self.done().await;
    }
}
