//! src/kinds/ssh/master.js: the shared connection to a server (a ControlMaster of ssh), and the words of every ssh.
//! The checks of the owner's words (`parseJump`, `checkSshOptions`, `knownHostsFiles`) are in `ksp_base`.

use crate::error_lines::{self, ErrorLines};
use crate::password_login::saved_password_login;
use ksp_base::allowlist::tokenize_ssh_command;
use ksp_base::exec::{self, Options, Ran};
use ksp_base::jumps::{MAX_JUMPS, parse_jump};
use ksp_base::login_texts::{HELPER_NO_ANSWER, NOT_ANSWERED, end_text};
use ksp_base::session::{command_line, holds_socket, pid_gone, process_start_time, ps_env, signal};
use ksp_base::started::{self, Noted, Program};
use ksp_base::traits::{AskLogin, AskResult, Boxed, Master, MasterOpen, OpenFailed, SshConnections, Stop};
use ksp_base::{Env, js, paths};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::sync::{Mutex as TurnOf, OwnedMutexGuard, watch};
use tokio::task::spawn_blocking;
use tokio::time::{Instant, sleep};

fn owned<const N: usize>(words: [&str; N]) -> impl Iterator<Item = String> {
    words.into_iter().map(str::to_owned)
}

/// The words of one jump without its server, and the server: ssh, ksproxy's fixed options, the owner's options, and
/// the connect timeout after them, so that a value of the owner wins.
pub fn jump_words(jump: &str) -> Result<(Vec<String>, String), String> {
    let jump = parse_jump(&tokenize_ssh_command(jump).map_err(|error| error.message)?)?;
    let words = owned(["ssh", "-T", "-e", "none", "-o", "BatchMode=yes"])
        .chain(jump.options)
        .chain(owned(["-o", "ConnectTimeout=10"]))
        .collect();
    Ok((words, jump.server))
}

/// The text that goes before the agent's command: empty without jumps, None when the jumps cannot be used.
pub fn jump_prefix(jumps: Option<&Value>) -> Option<String> {
    let Some(jumps) = jumps else {
        return Some(String::new());
    };
    let jumps = jumps.as_array().filter(|list| (1..=MAX_JUMPS).contains(&list.len()))?;
    let parts = jumps.iter().map(|jump| {
        let (words, server) = jump_words(jump.as_str()?).ok()?;
        Some(format!("{} {server} --", words.join(" ")))
    });
    Some(parts.collect::<Option<Vec<_>>>()?.join(" "))
}

/// How the ssh that opens a shared connection logs in.
#[derive(Debug, Clone, Copy, Default)]
pub struct Login<'a> {
    pub identity_file: Option<&'a str>,
    /// The owner's settings, each `Key=Value`.
    pub options: &'a [String],
    /// It may ask no question.
    pub batch: bool,
    /// It gets a saved password through the helper.
    pub password: bool,
}

/// The words of the ssh that opens a shared connection. ssh keeps the first value it gets for a setting: so the
/// owner's options and the key come after the settings that the owner can never change and before the others.
///
/// `password` drops `batch`, since BatchMode=yes would switch the password off, and says no, as the owner's ssh config
/// may say yes. Without an identity file it asks for the password before any key of the agent.
pub fn master_args(socket: &str, host: &str, extra: &[String], login: Login<'_>) -> Vec<String> {
    let mut words: Vec<String> = owned(["-M", "-N", "-f"]).collect();
    if login.password {
        words.extend(owned(["-o", "BatchMode=no", "-o", "NumberOfPasswordPrompts=1"]));
    } else if login.batch {
        words.extend(owned(["-o", "BatchMode=yes"]));
    }
    words.extend(["-o".into(), format!("ControlPath={socket}")]);
    words.extend(owned(["-o", "ControlPersist=no", "-o", "ExitOnForwardFailure=yes"]));
    for setting in login.options {
        words.extend(["-o".into(), setting.clone()]);
    }
    if let Some(file) = login.identity_file {
        words.extend(owned(["-i", file, "-o", "IdentitiesOnly=yes"]));
    } else if login.password {
        words.extend(owned(["-o", "PreferredAuthentications=keyboard-interactive,password"]));
    }
    words.extend(owned(["-o", "ServerAliveInterval=30", "-o", "ServerAliveCountMax=3"]));
    words.extend_from_slice(extra);
    words.extend(owned(["--", host]));
    words
}

/// The words of an ssh that asks the shared connection: `check` or `exit`.
pub fn control_args(socket: &str, op: &str, host: &str) -> Vec<String> {
    owned(["-S", socket, "-O", op, host]).collect()
}

/// The ssh configuration of a session, from the name and the socket of each target: a host that only the shared
/// connection answers for.
pub fn ssh_config_text<'a>(targets: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let hosts = targets.into_iter().map(|(name, socket)| {
        format!(
            "Host {name}
  HostName ksproxy.invalid
  ControlPath {socket}
  ControlMaster no
  BatchMode yes
  IdentityAgent none
  IdentitiesOnly yes
  IdentityFile /dev/null
  PubkeyAuthentication no
  PasswordAuthentication no
  KbdInteractiveAuthentication no
  ProxyCommand /usr/bin/false
  UserKnownHostsFile /dev/null
"
        )
    });
    hosts.collect::<Vec<_>>().join("\n")
}

/// The words of the ssh of one command.
pub fn exec_args(config_file: &str, name: &str, command: &str) -> Vec<String> {
    owned(["-F", config_file, "-T", name, "--", command]).collect()
}

/// The pid of the shared connection in what `ssh -O check` writes on standard error, `Master running (pid=N)`.
pub fn master_pid(text: &str) -> Option<i32> {
    const START: &str = "Master running (pid=";
    let digits = text.match_indices(START).find_map(|(at, _)| {
        let rest = text.get(at + START.len()..)?;
        let end = rest.find(|c| !js::is_digit(c))?;
        (end > 0 && rest.get(end..)?.starts_with(')')).then(|| rest.get(..end))?
    })?;
    digits.parse().ok().filter(|pid| *pid > 0)
}

/// The environment of an ssh that may not ask a question: any question (a password, a passphrase, a host key) goes to
/// /usr/bin/false, which answers nothing, also in an ssh that this ssh starts. OpenSSH 8.4 or later reads it.
pub fn no_question_env(env: &Env) -> Env {
    let mut env = env.clone();
    env.insert("SSH_ASKPASS".into(), "/usr/bin/false".into());
    env.insert("SSH_ASKPASS_REQUIRE".into(), "force".into());
    env
}

const CONTROL_LIMIT: Duration = Duration::from_millis(5000);
const STOPPED: &str = "stopped";

/// Runs an ssh that asks the shared connection.
async fn control(socket: &str, op: &str, host: &str, env: &Env, limit: Duration) -> Ran {
    let words = control_args(socket, op, host);
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let options = Options {
        timeout: limit,
        ..Options::new(env)
    };
    exec::run(&paths::ssh_bin(env), &words, options).await
}

/// Whether the shared connection still answers.
pub async fn check_master(socket: &str, host: &str, env: &Env) -> bool {
    control(socket, "check", host, env, CONTROL_LIMIT).await.exit_code == Some(0)
}

/// Whether the command line of the process holds the socket path; asked of `ps` on a thread that may wait.
async fn holds(pid: i32, socket: &str) -> bool {
    let socket = socket.to_owned();
    let asked = spawn_blocking(move || holds_socket(command_line(pid).as_deref(), &socket));
    asked.await.unwrap_or(false)
}

/// Waits up to `limit`, looking every 50 ms, for the process to be gone; true when it is.
async fn wait_gone(pid: i32, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    while !pid_gone(pid) && Instant::now() < deadline {
        sleep(Duration::from_millis(50)).await;
    }
    pid_gone(pid)
}

/// How long the steps of `close_master` may take.
#[derive(Debug, Clone, Copy)]
pub struct CloseTimes {
    /// `ssh -O exit`.
    pub exit: Duration,
    /// Until the process is gone after it.
    pub wait: Duration,
    /// Until the process is gone after SIGTERM.
    pub term: Duration,
}

impl Default for CloseTimes {
    fn default() -> Self {
        CloseTimes {
            exit: CONTROL_LIMIT,
            wait: Duration::from_millis(1000),
            term: Duration::from_millis(2000),
        }
    }
}

/// Stops the shared connection of `socket` by its pid, when `-O exit` did not end it: SIGTERM, then SIGKILL, each only
/// when the process is still there after its time and its command line holds the socket path. So a process that got a
/// pid again is not signalled, apart from the short time between a check and its signal.
pub async fn stop_master(pid: i32, socket: &str, times: CloseTimes) {
    if pid <= 0 {
        return;
    }
    for (limit, number) in [(times.wait, libc::SIGTERM), (times.term, libc::SIGKILL)] {
        if wait_gone(pid, limit).await || !holds(pid, socket).await || signal(pid, number).is_err() {
            return;
        }
    }
}

/// The shared connections that are in the list of this process, by socket. A connection is listed once its pid is
/// known, with the start time of that process, which begins only after the login.
static LISTED: LazyLock<Mutex<HashMap<String, (i32, Noted)>>> = LazyLock::new(Mutex::default);

fn listed() -> MutexGuard<'static, HashMap<String, (i32, Noted)>> {
    LISTED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lists it at once, as `ps` takes its time and ksproxy can end meanwhile, then again with what `ps` gave.
async fn list(socket: &str, pid: i32, env: &Env) {
    let ssh = paths::ssh_bin(env);
    let program = |started_at| Program {
        program: &ssh,
        group: false,
        started_at,
        socket: Some(socket),
    };
    let id = u32::try_from(pid).ok();
    match started::starting() {
        Some(starting) => {
            let noted = starting.noted(id, &program(None));
            // An earlier one of this socket is only here when nothing ended it: it stays in the list of the process.
            listed().insert(socket.to_owned(), (pid, noted));
        }
        // ksproxy is ending: its list is closed, and nothing else would end this connection.
        None => {
            signal(pid, libc::SIGKILL).ok();
            return;
        }
    }
    let started_at = spawn_blocking(move || process_start_time(pid)).await.ok().flatten();
    if let Some(started_at) = started_at.and_then(|ms| u64::try_from(ms).ok()) {
        list_again(socket, pid, &program(Some(started_at)));
    }
}

/// Lists the connection with its start in place of its entry, when the entry of the socket is still that of the pid.
fn list_again(socket: &str, pid: i32, program: &Program<'_>) {
    let mut listed = listed();
    if let Some((_, noted)) = listed.get_mut(socket).filter(|(known, _)| *known == pid) {
        let exact = started::noted(u32::try_from(pid).ok(), program);
        std::mem::replace(noted, exact).forget();
    }
}

/// Takes the connection of `socket` out of the list once no process of its pid holds the socket: it ended, or it is a
/// zombie.
async fn unlist(socket: &str) {
    let known = listed().get(socket).map(|(pid, _)| *pid);
    let Some(pid) = known else {
        return;
    };
    if !pid_gone(pid) && holds(pid, socket).await {
        return;
    }
    take_out(socket, pid);
}

/// Takes the entry of the socket out when it is still that of the pid: another open can have listed its own meanwhile.
fn take_out(socket: &str, pid: i32) {
    let mut listed = listed();
    if listed.get(socket).is_some_and(|(known, _)| *known == pid)
        && let Some((_, noted)) = listed.remove(socket)
    {
        noted.forget();
    }
}

/// The opens and closes of one socket go one after the other: the clean-up of an open that was dropped knows only the
/// socket, and would else end the connection of the next open.
static TURNS: LazyLock<Mutex<HashMap<String, Weak<TurnOf<()>>>>> = LazyLock::new(Mutex::default);

type Turn = OwnedMutexGuard<()>;

fn turns_of(socket: &str) -> Arc<TurnOf<()>> {
    let mut turns = TURNS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(turn) = turns.get(socket).and_then(Weak::upgrade) {
        return turn;
    }
    turns.retain(|_, turn| turn.strong_count() > 0);
    let turn = Arc::default();
    turns.insert(socket.to_owned(), Arc::downgrade(&turn));
    turn
}

/// Asks the shared connection to exit, stops it by its pid when that did not end it, then removes the socket file. It
/// never fails.
///
/// It waits for an open or a close of the socket that runs. An open at the begin of `start` has no stop and can have the
/// turn for its whole `OPEN_LIMIT`, while ssh asks the owner: so end or await the open of a socket before its close.
pub async fn close_master(socket: &str, host: &str, pid: Option<i32>, env: &Env, times: CloseTimes) {
    let _turn = turns_of(socket).lock_owned().await;
    close_now(socket, host, pid, env, times).await;
}

/// `close_master` of whoever has the turn of the socket.
async fn close_now(socket: &str, host: &str, pid: Option<i32>, env: &Env, times: CloseTimes) {
    control(socket, "exit", host, env, times.exit).await;
    if let Some(pid) = pid {
        stop_master(pid, socket, times).await;
    }
    unlist(socket).await;
    // As well as it can: a socket that is no file any more stays.
    fs::remove_file(socket).ok();
}

/// Closes every connection whose socket a killed run left in the folder, the tunnels of clusters included.
pub async fn close_stale_sockets(dir: &str, env: &Env) {
    let own = [
        paths::REVIEW_SOCKET_NAME,
        paths::CALL_SOCKET_NAME,
        paths::CONTROL_SOCKET_NAME,
        paths::ASK_SOCKET_NAME,
    ];
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.ends_with(".pid") && !name.ends_with(".err") && !own.contains(&name.as_str()))
        .collect();
    names.sort_by(|a, b| js::compare_units(a, b));
    for name in names {
        let socket = js::path::join(&[dir, &name]);
        close_master(&socket, "stale", None, env, CloseTimes::default()).await;
    }
}

/// Why the identity file cannot be given to ssh: it must be there and be a regular file, a link to one included. The
/// file is never opened. ssh would only warn about a missing file and then try its default keys, which is not what the
/// owner wrote.
fn identity_problem(file: &str) -> Option<String> {
    match fs::metadata(file) {
        Err(_) => Some(format!("identity file not found: {file}")),
        Ok(stat) if !stat.is_file() => Some(format!("identity file is not a regular file: {file}")),
        Ok(_) => None,
    }
}

fn is_on(stop: Option<&Stop>) -> bool {
    stop.is_some_and(|stop| *stop.borrow())
}

/// Waits until the stop is true; for ever without one, or when its sender is gone before.
async fn turned(stop: Option<Stop>) {
    if let Some(mut stop) = stop
        && stop.wait_for(|on| *on).await.is_ok()
    {
        return;
    }
    std::future::pending().await
}

/// Runs `work` with a stop that is true once one of the two is (`AbortSignal.any`).
async fn with_either<T>(one: Option<Stop>, other: Option<Stop>, work: impl AsyncFnOnce(Stop) -> T) -> T {
    let (send, stop) = watch::channel(is_on(one.as_ref()) || is_on(other.as_ref()));
    let mut working = std::pin::pin!(work(stop));
    tokio::select! {
        done = &mut working => return done,
        () = turned(one) => {}
        () = turned(other) => {}
    }
    send.send_replace(true);
    working.await
}

/// The process of a shared connection that answers no check, by its line in `ps`. ssh keeps the line that it was started
/// with when it goes to the background; it sets another only for ControlPersist, which `master_args` switches off.
async fn pid_by_socket(socket: &str) -> Option<i32> {
    let env = ps_env(&Env::from_process());
    let options = Options {
        timeout: CONTROL_LIMIT,
        max_bytes: 16 * 1024 * 1024,
        ..Options::new(&env)
    };
    let listed = exec::run(
        "ps",
        &["-A", "-ww", "-o", "pid=", "-o", "uid=", "-o", "command="],
        options,
    )
    .await;
    // SAFETY: geteuid only reads the user of this process, and cannot fail.
    let user = unsafe { libc::geteuid() };
    opened_by(&String::from_utf8_lossy(&listed.stdout), user, socket)
}

/// The first process of the user in the lines `PID UID COMMAND` whose command has the first words of `master_args` in a
/// row, and the socket as `ControlPath=SOCKET`: a word such as `-M` or the socket alone can stand in the line of any
/// program.
fn opened_by(listed: &str, user: u32, socket: &str) -> Option<i32> {
    let control = format!(" ControlPath={socket}");
    listed.lines().find_map(|line| {
        let (pid, rest) = js::trim(line).split_once(' ')?;
        let (uid, command) = js::trim_start(rest).split_once(' ')?;
        let mut after = command.match_indices(&control);
        let whole = after.any(|(at, found)| {
            let rest = command.get(at + found.len()..).unwrap_or_default();
            rest.is_empty() || rest.starts_with(js::is_space)
        });
        let ours = uid.parse() == Ok(user) && command.contains(" -M -N -f ") && whole;
        pid.parse().ok().filter(|_| ours)
    })
}

/// The end of an open that was stopped: the connection, if the ssh already made one, is closed by the pid that a check
/// gives, and the socket file is removed. Gives the error, `stopped` when there is no other.
async fn stopped_open(socket: &str, host: &str, env: &Env, error: Option<String>) -> String {
    let check = control(socket, "check", host, env, CONTROL_LIMIT).await;
    let mut pid = master_pid(&String::from_utf8_lossy(&check.stderr));
    if pid.is_none() && fs::metadata(socket).is_ok() {
        pid = pid_by_socket(socket).await;
    }
    close_now(socket, host, pid, env, CloseTimes::default()).await;
    error.unwrap_or_else(|| STOPPED.into())
}

/// The text of an ssh with a saved password that failed by itself, while its login has no text. `open`: a question of
/// the login was open when the ssh ended, so when the time ran out it was not answered. Else a SIGKILL that is not of
/// the time limit is the program file of the helper, which ends the ssh that asked when the helper got no answer.
fn password_end(result: &AskResult, name: &str, ran: &Ran, open: bool) -> String {
    if ran.timed_out && open {
        return NOT_ANSWERED.into();
    }
    if ran.signal == Some("SIGKILL") && !ran.timed_out {
        return HELPER_NO_ANSWER.into();
    }
    let error = result.error.as_deref();
    end_text(error, result.given, name, ran.exit_code)
}

/// The ssh of an open is in no group of its own, so `exec::run` does not list it; it is listed while it runs, as it may
/// wait long for a login. Dropped with the open, whose run ends the ssh.
struct Running(Option<Noted>);

impl Running {
    fn note(&mut self, pid: u32, program: &str, socket: &str) {
        let program = Program {
            program,
            group: false,
            started_at: None,
            socket: Some(socket),
        };
        match started::starting() {
            Some(starting) => self.0 = Some(starting.noted(Some(pid), &program)),
            // ksproxy began to end after the spawn: its list is closed, and nothing else would end this ssh.
            None => {
                i32::try_from(pid).ok().and_then(|pid| signal(pid, libc::SIGKILL).ok());
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(noted) = self.0.take() {
            noted.forget();
        }
    }
}

/// Work that is done only when the open that holds it is dropped half way: Node runs each open to its end. It needs the
/// runtime; what a runtime that is going leaves is ended with the list of this process.
pub(crate) struct GivenUp {
    socket: String,
    /// The turn of the socket, when the one who gives up has it already.
    turn: Option<Turn>,
    work: Option<Boxed<'static, ()>>,
}

impl GivenUp {
    /// `work` has the turn of the socket from the drop to its end.
    fn then(socket: &str, turn: Option<Turn>, work: impl Future<Output = ()> + Send + 'static) -> Self {
        GivenUp {
            socket: socket.to_owned(),
            turn,
            work: Some(Box::pin(work)),
        }
    }

    /// Closes a connection that is open.
    pub(crate) fn closing(socket: &str, host: &str, pid: Option<i32>, env: &Env) -> Self {
        let (own, host, env) = (socket.to_owned(), host.to_owned(), env.clone());
        Self::then(socket, None, async move {
            close_now(&own, &host, pid, &env, CloseTimes::default()).await;
        })
    }

    /// The open came to its end.
    pub(crate) fn never(mut self) {
        self.work = None;
    }
}

impl Drop for GivenUp {
    fn drop(&mut self) {
        let (Some(work), Ok(runtime)) = (self.work.take(), Handle::try_current()) else {
            return;
        };
        // The turn is taken here and not in the task: an open could come before it. When another has it already, that
        // is an open or a close of this socket, which ends the old connection itself.
        let turn = self
            .turn
            .take()
            .or_else(|| turns_of(&self.socket).try_lock_owned().ok());
        if let Some(turn) = turn {
            runtime.spawn(async move {
                work.await;
                drop(turn);
            });
        }
    }
}

/// How long the ssh of an open may take, its questions included.
pub const OPEN_LIMIT: Duration = Duration::from_millis(120_000);

/// Opens the shared connection and gives its pid, which comes from the last `-O check`; None when ssh does not write it.
///
/// The key and the options go to the ssh that opens the connection only. `stop`: once it is true no `-M` starts, the
/// one that runs is killed at once, and a connection it made already is closed again. `batch`: neither that ssh nor one
/// that it starts for a ProxyJump can ask a question.
///
/// `login`, for a saved password: first the trial of its program file; when it fails nothing runs. The ssh gets the
/// environment of the login, which ends it as the stop does, and `batch` is not used. The text of the login comes
/// before the others, but a stop by the caller stays `stopped`. The login is ended as soon as the ssh ended.
pub(crate) async fn open_once(
    open: &MasterOpen<'_>,
    login: Option<&dyn AskLogin>,
    limit: Duration,
    env: &Env,
) -> Result<Option<i32>, String> {
    let (socket, host, stop) = (open.socket, open.host, open.stop.as_ref());
    if let Some(problem) = open.identity_file.and_then(identity_problem) {
        // The text holds the path, which is a private file for a key from a source.
        return Err((open.hide)(&problem));
    }
    let ends = login.map(AskLogin::stop);
    let turn = tokio::select! {
        biased;
        turn = turns_of(socket).lock_owned() => turn,
        () = turned(open.stop.clone()) => return Err(STOPPED.into()),
        () = turned(ends.clone()) => return Err(STOPPED.into()),
    };
    close_now(socket, host, None, env, CloseTimes::default()).await;
    if is_on(stop) {
        return Err(STOPPED.into());
    }
    if let Some(login) = login {
        // The end of the login stops the trial too.
        let trial = with_either(ends.clone(), open.stop.clone(), async |stop| {
            let options = Options {
                timeout: Duration::from_millis(10_000),
                stop: Some(stop),
                ..Options::new(login.env())
            };
            exec::run(login.program(), &[], options).await
        })
        .await;
        if is_on(stop) || is_on(ends.as_ref()) {
            return Err(STOPPED.into());
        }
        if trial.exit_code != Some(0) {
            return Err(format!(
                "the ssh helper cannot run in {}",
                js::path::dirname(login.program())
            ));
        }
    }
    // Under `start --interactive` the standard error of the ssh goes to a file that is read from now on, so that a line
    // that comes before a question of the ssh is shown before it.
    let error_file = format!("{socket}.err");
    let lines = error_lines::route().map(|route| ErrorLines::follow(&error_file, open, route));
    let given_up = {
        let (socket, host, env, lines) = (socket.to_owned(), host.to_owned(), env.clone(), lines.clone());
        GivenUp::then(open.socket, Some(turn), async move {
            if let Some(lines) = lines {
                lines.stop();
            }
            stopped_open(&socket, &host, &env, None).await;
        })
    };
    let made = make_connection(open, login, ends, limit, env, lines).await;
    given_up.never();
    made
}

/// The ssh of an open, from its start to the check of what it made.
async fn make_connection(
    open: &MasterOpen<'_>,
    login: Option<&dyn AskLogin>,
    ends: Option<Stop>,
    limit: Duration,
    env: &Env,
    lines: Option<Arc<ErrorLines>>,
) -> Result<Option<i32>, String> {
    let (socket, host, stop) = (open.socket, open.host, open.stop.as_ref());
    let error_file = format!("{socket}.err");
    let quiet = open.batch.then(|| no_question_env(env));
    let ssh_env = login.map_or(quiet.as_ref().unwrap_or(env), AskLogin::env);
    let words = master_args(
        socket,
        host,
        open.extra,
        Login {
            identity_file: open.identity_file,
            options: open.options,
            batch: open.batch,
            password: login.is_some(),
        },
    );
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let program = paths::ssh_bin(env);
    let mut running = Running(None);
    let ran = with_either(ends.clone(), open.stop.clone(), async |stop| {
        let options = Options {
            inherit: true,
            stderr_file: lines.is_some().then_some(error_file.as_str()),
            timeout: limit,
            stop: Some(stop),
            on_spawn: Some(Box::new(|pid| {
                if let Some(login) = login {
                    login.started(pid);
                }
                running.note(pid, &program, socket);
            })),
            ..Options::new(ssh_env)
        };
        exec::run(&program, &words, options).await
    })
    .await;
    drop(running);
    if let Some(lines) = &lines {
        lines.read();
        if fs::metadata(socket).is_err() {
            lines.stop();
        }
    }
    // Whether the login ended during the ssh, and whether a question was open; then its end, at once, so that a
    // question still in the terminal stops with the ssh, before any clean-up.
    let ended = is_on(ends.as_ref());
    let asking = login.is_some_and(AskLogin::question_open);
    if let Some(login) = login {
        login.end();
    }
    let result = login.map(AskLogin::result);
    if is_on(stop) {
        return Err(stopped_open(socket, host, env, None).await);
    }
    if ended {
        // Its own text, or `stopped` when the helper was closed (the end of start).
        let error = result.and_then(|result| result.error);
        return Err(stopped_open(socket, host, env, error).await);
    }
    if let Some(why) = ran.spawn_error {
        return Err(why);
    }
    if ran.exit_code != Some(0) {
        let code = ran.exit_code.map_or_else(|| "null".into(), |code| code.to_string());
        return Err(match (login, &result) {
            (Some(login), Some(result)) => password_end(result, login.name(), &ran, asking),
            _ => format!("ssh exited with code {code}"),
        });
    }
    let check = control(socket, "check", host, env, CONTROL_LIMIT).await;
    if is_on(stop) {
        return Err(stopped_open(socket, host, env, None).await);
    }
    if check.exit_code != Some(0) {
        let text = "the connection did not stay open".to_owned();
        return Err(stopped_open(socket, host, env, Some(text)).await);
    }
    let pid = master_pid(&String::from_utf8_lossy(&check.stderr));
    if let Some(pid) = pid {
        list(socket, pid, env).await;
    }
    Ok(pid)
}

/// `open_master` with another time limit than `OPEN_LIMIT`: only tests change it.
pub async fn open_master_within(mut open: MasterOpen<'_>, limit: Duration, env: &Env) -> Result<Master, OpenFailed> {
    if let Some(login) = open.login.take() {
        return saved_password_login(&open, login, limit, env).await;
    }
    let pid = open_once(&open, None, limit, env).await?;
    Ok(Master {
        pid,
        unused_secrets: Vec::new(),
    })
}

/// The shared connections of the real ssh.
pub struct Masters;

impl SshConnections for Masters {
    fn open_master<'a>(&'a self, open: MasterOpen<'a>, env: &'a Env) -> Boxed<'a, Result<Master, OpenFailed>> {
        Box::pin(open_master_within(open, OPEN_LIMIT, env))
    }

    fn close_master<'a>(&'a self, socket: &'a str, host: &'a str, pid: Option<i32>, env: &'a Env) -> Boxed<'a, ()> {
        Box::pin(close_master(socket, host, pid, env, CloseTimes::default()))
    }

    fn check_master<'a>(&'a self, socket: &'a str, host: &'a str, env: &'a Env) -> Boxed<'a, bool> {
        Box::pin(check_master(socket, host, env))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELPER: &str = "master::tests::a_ksproxy_that_is_ending";

    /// Run by the test below in a process of its own, as the end of the list is the end of the process.
    #[test]
    fn a_ksproxy_that_is_ending() {
        let Ok(folder) = std::env::var("KSP_TEST_ENDING") else {
            return;
        };
        let mut env = Env::from_process();
        env.insert("KSPROXY_STATE_DIR".into(), folder);
        let _list = started::open_list(&env).unwrap();
        let mut ssh = exec::command("sleep", &env).arg("60").spawn().unwrap();
        started::end_listed();
        let mut running = Running(None);
        running.note(ssh.id(), "sleep", "/s");
        assert!(running.0.is_none());
        assert_eq!(ssh.wait().unwrap().code(), None);
        // The same for a connection whose pid is known only then.
        let mut ssh = exec::command("sleep", &env).arg("60").spawn().unwrap();
        let pid = i32::try_from(ssh.id()).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        runtime.block_on(list("/late", pid, &env));
        assert_eq!(ssh.wait().unwrap().code(), None);
        assert!(!listed().contains_key("/late"));
    }

    #[test]
    fn only_an_ssh_that_opened_the_socket_is_found() {
        let words = master_args("/s/tnl-1", "web1", &[], Login::default()).join(" ");
        let own = format!("  42   501 /usr/bin/ssh {words}");
        let find = |lines: &[&str]| opened_by(&lines.join("\n"), 501, "/s/tnl-1");
        assert_eq!(find(&[&own]), Some(42));
        let batch = Login {
            batch: true,
            ..Login::default()
        };
        let batch = master_args("/s/tnl-1", "web1", &[], batch).join(" ");
        assert_eq!(find(&[&format!("7 501 ssh {batch}")]), Some(7));
        // The socket can be the last word of the line.
        assert_eq!(find(&["7 501 ssh -M -N -f -o ControlPath=/s/tnl-1"]), Some(7));
        for other in [
            own.replace("501", "502"),
            own.replace(" -N", ""),
            own.replace("-M -N -f", "-N -M -f"),
            own.replace("ControlPath=", ""),
            own.replace("ControlPath=", "xControlPath="),
            own.replace("/s/tnl-1", "/s/tnl-12"),
            "42 501 less -M /s/tnl-1".into(),
            "42 501".into(),
            "-1".into(),
            String::new(),
        ] {
            assert_eq!(find(&[&other]), None, "{other}");
            // It hides no other line.
            assert_eq!(find(&[&other, &own.replace("42", "43")]), Some(43), "{other}");
        }
    }

    const STARTS: &str = "master::tests::a_ksproxy_that_lists_a_start";

    /// Run by the test below in a process of its own, which has a list.
    #[test]
    fn a_ksproxy_that_lists_a_start() {
        let Ok(folder) = std::env::var("KSP_TEST_STARTS") else {
            return;
        };
        let mut env = Env::from_process();
        env.insert("KSPROXY_STATE_DIR".into(), folder.clone());
        let list = started::open_list(&env).unwrap();
        let mut ssh = exec::command("sleep", &env).arg("60").spawn().unwrap();
        let pid = i32::try_from(ssh.id()).unwrap();
        let program = |started_at| Program {
            program: "sleep",
            group: false,
            started_at,
            socket: None,
        };
        listed().insert("/s".into(), (pid, started::noted(Some(ssh.id()), &program(None))));
        let starts = || {
            let file = fs::read_dir(format!("{folder}/started"))
                .unwrap()
                .next()
                .unwrap()
                .unwrap();
            let kept = js::parse(&fs::read_to_string(file.path()).unwrap()).unwrap();
            let programs = kept["programs"].as_array().unwrap().clone();
            programs
                .iter()
                .map(|one| one["startedAt"].as_u64().unwrap())
                .collect::<Vec<_>>()
        };
        let before = starts();
        // Another open has listed its own connection meanwhile.
        list_again("/s", pid + 1, &program(Some(7)));
        assert_eq!(starts(), before);
        list_again("/s", pid, &program(Some(7)));
        assert_eq!(starts(), [7]);
        drop(list);
        ssh.wait().unwrap();
    }

    #[test]
    fn a_start_goes_only_to_the_entry_of_its_pid() {
        run_alone(STARTS, "KSP_TEST_STARTS");
    }

    #[test]
    fn an_entry_goes_only_with_its_own_pid() {
        let program = Program {
            program: "ssh",
            group: false,
            started_at: None,
            socket: Some("/taken"),
        };
        listed().insert("/taken".into(), (2, started::noted(None, &program)));
        take_out("/taken", 1);
        assert!(listed().contains_key("/taken"));
        take_out("/taken", 2);
        assert!(!listed().contains_key("/taken"));
    }

    // The end of ksproxy comes after the start of the ssh and before it is in the list.
    #[test]
    fn an_ssh_that_no_list_takes_any_more_is_ended() {
        run_alone(HELPER, "KSP_TEST_ENDING");
    }

    /// Runs one test in a process of its own, with a new folder in the variable.
    fn run_alone(test: &str, variable: &str) {
        let folder = std::env::temp_dir().join(format!("{variable}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let mut env = Env::from_process();
        env.insert(variable.into(), folder.to_str().unwrap().into());
        let own = std::env::current_exe().unwrap();
        let ran = exec::command(own.to_str().unwrap(), &env)
            .args(["--exact", test])
            .output()
            .unwrap();
        fs::remove_dir_all(&folder).unwrap();
        let out = String::from_utf8_lossy(&ran.stdout);
        assert!(ran.status.success() && out.contains("1 passed"), "{out}");
    }

    #[test]
    fn the_words_of_a_missing_code_are_those_of_node() {
        let result = |given, error: Option<&str>| AskResult {
            asked: given,
            given,
            error: error.map(str::to_owned),
        };
        let ran = |exit_code, signal, timed_out| Ran {
            exit_code,
            signal,
            timed_out,
            ..Ran::default()
        };
        let late = ran(None, Some("SIGKILL"), true);
        let text = "ssh exited with code null after it got P; if the server refused it, replace it";
        assert_eq!(password_end(&result(true, None), "P", &late, false), text);
        assert_eq!(
            password_end(&result(false, None), "P", &late, false),
            "ssh exited with code null"
        );
        assert_eq!(password_end(&result(true, Some("own")), "P", &late, false), "own");
        assert_eq!(password_end(&result(false, None), "P", &late, true), NOT_ANSWERED);
        let killed = ran(None, Some("SIGKILL"), false);
        assert_eq!(password_end(&result(true, None), "P", &killed, true), HELPER_NO_ANSWER);
    }
}
