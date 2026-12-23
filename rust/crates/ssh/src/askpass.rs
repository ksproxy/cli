//! src/kinds/ssh/askpass.js: the side of `ksproxy start` for a saved ssh password: the socket `ask-sock` in the socket
//! folder, the program file `ssh-askpass` in the session folder, one token per login, and the decision on each question
//! that ssh asks the helper (`ssh_askpass`). The value is only ever written to the helper's connection: never to an
//! argument, a variable or a file.

use crate::fault::{Panicked, caught};
use crate::ssh_askpass::{MAX_ASK_LINE_BYTES, fits_one_line, whole_line};
use ksp_base::js::{self, system_error};
use ksp_base::login_texts::{CANNOT_SHOW, HELPER_NO_ANSWER, NO_TERMINAL, NOT_ANSWERED, RECONNECT_CANNOT, refused_text};
use ksp_base::self_part::{PART_VARIABLE, Part};
use ksp_base::text::sanitize_for_terminal;
use ksp_base::traits::{AskLogin, AskResult, Boxed, OwnerTerminal, Stop, Typed};
use ksp_base::{Env, Object, paths};
use serde_json::json;
use std::collections::HashMap;
use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until};

pub const ASK_PROGRAM_NAME: &str = "ssh-askpass";
pub const MAX_ASK_CONNECTIONS: usize = 8;
const MAX_SHOWN_CHARS: usize = 200;

/// Whether the question is one for a password, as OpenSSH writes it: "root@web1's password: ", "(root@web1) Password: ",
/// "Password:", "Password for root@web1:".
///
/// `/^(?:\([^()\s]+@[^()\s]+\) )?(?:\S+@\S+'s )?password(?: for \S+)?: ?$/i`
pub fn is_password_question(prompt: &str) -> bool {
    let asks = |rest: &str| {
        let Some(rest) = after_word(rest, "password") else {
            return false;
        };
        let rest = rest.strip_suffix(' ').unwrap_or(rest);
        let Some(who) = rest.strip_suffix(':') else {
            return false;
        };
        who.is_empty() || after_word(who, " for ").is_some_and(|name| !name.is_empty() && !name.contains(js::is_space))
    };
    let with_owner = |rest: &str| asks(rest) || after_login(rest).is_some_and(asks);
    with_owner(prompt) || after_brackets(prompt).is_some_and(with_owner)
}

/// What follows `\S+@\S+'s ` at the start.
fn after_login(text: &str) -> Option<&str> {
    let (login, after) = text.split_once(' ')?;
    let (owner, end) = login.split_at_checked(login.len().checked_sub(2)?)?;
    let whole = end.eq_ignore_ascii_case("'s") && !owner.contains(js::is_space) && names_login(owner);
    whole.then_some(after)
}

/// What follows `\([^()\s]+@[^()\s]+\) ` at the start.
fn after_brackets(text: &str) -> Option<&str> {
    let (login, after) = text.strip_prefix('(')?.split_once(") ")?;
    let whole = !login.contains(|c| js::is_space(c) || c == '(' || c == ')') && names_login(login);
    whole.then_some(after)
}

/// What follows the word at the start, in any letter case.
fn after_word<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let (start, rest) = text.split_at_checked(word.len())?;
    start.eq_ignore_ascii_case(word).then_some(rest)
}

/// Whether an "@" stands in the text with something on both sides.
fn names_login(text: &str) -> bool {
    text.char_indices()
        .any(|(at, c)| c == '@' && at > 0 && at + 1 < text.len())
}

/// None when ssh can take the value whole as one answer, else the refusal; the value is never in it.
pub fn ssh_password_problem(name: &str, value: &str) -> Option<String> {
    (!fits_one_line(value))
        .then(|| format!("{name} cannot be an ssh password: it has a line end or is longer than 1023 bytes"))
}

/// What a question gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Password,
    /// The password question again: the server refused the value.
    Refused,
    /// It goes to the owner.
    Other,
}

/// The decision on one question whose token is that of a login that runs: the password for the password question of the
/// ssh that ksproxy started, once; every other question goes to the owner.
pub fn decide(pid: u64, started: Option<u32>, prompt: &str, asked: bool) -> Decision {
    if started.map(u64::from) != Some(pid) || !is_password_question(prompt) {
        Decision::Other
    } else if asked {
        Decision::Refused
    } else {
        Decision::Password
    }
}

/// The question of ssh as the terminal shows it: line by line, each cleaned and cut, the first one naming the target,
/// the last one ending with (hidden). `jump`: the question comes from another ssh than the started one, as the ssh of a
/// jump; the first line says so, as the server that asks is then not the target.
pub fn question_text(target: &str, text: &str, jump: bool) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<&str> = text.split('\n').collect();
    while lines.len() > 1 && lines.last() == Some(&"") {
        lines.pop();
    }
    let shown = lines.iter().map(|line| {
        let clean = sanitize_for_terminal(line);
        if js::len(&clean) > MAX_SHOWN_CHARS {
            format!("{}...", js::slice(&clean, 0, Some(MAX_SHOWN_CHARS as i64)))
        } else {
            clean
        }
    });
    let shown = shown.collect::<Vec<_>>().join("\n");
    let way = if jump { "a jump to " } else { "" };
    let whole = format!("ssh of {way}{}: {shown}", sanitize_for_terminal(target));
    // Only the last line loses the white space at its end.
    let (first, last) = whole.rsplit_once('\n').map_or(("", whole.as_str()), |(first, last)| {
        (whole.get(..=first.len()).unwrap_or(first), last)
    });
    format!("{first}{} (hidden) ", js::trim_end(last))
}

/// A question of ssh for the owner.
pub struct Question<'a> {
    pub text: &'a str,
    pub target: &'a str,
    /// Of another ssh than the started one.
    pub jump: bool,
    /// Turns true when the login ends or the helper is gone.
    pub stop: Stop,
}

/// What a question gave. It has no `Debug`: the text can be a password.
pub enum Answered {
    Text(String),
    /// Cancelled, stopped or too long.
    Nothing,
    /// The text of why the login ends.
    Failed(String),
}

/// Who answers the questions of ssh but the one for the saved password.
pub trait Questions: Send + Sync {
    fn ask<'a>(&'a self, question: Question<'a>) -> Boxed<'a, Answered>;
}

/// The questions in the owner's terminal (`terminalQuestion`); None is a start without one.
pub struct TerminalQuestions(pub Option<Arc<dyn OwnerTerminal>>);

impl Questions for TerminalQuestions {
    fn ask<'a>(&'a self, question: Question<'a>) -> Boxed<'a, Answered> {
        Box::pin(async move {
            let Some(terminal) = self.0.as_ref().filter(|terminal| terminal.can_ask()) else {
                return Answered::Failed(NO_TERMINAL.into());
            };
            let prompt = question_text(question.target, question.text, question.jump);
            match terminal.ask_alone(&prompt, question.stop).await {
                Typed::Text(text) => Answered::Text(text),
                Typed::Cancelled | Typed::TooLong => Answered::Nothing,
            }
        })
    }
}

/// A text in single quotes for /bin/sh.
pub fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The program file that ssh runs as SSH_ASKPASS: `program`, a file of ksproxy, as its helper. When the helper gives no
/// answer, it ends the ssh that asks: else that ssh would send an empty password. Without an argument it is the trial,
/// which must never reach the kill.
pub fn program_text(program: &str) -> String {
    let call = format!("{PART_VARIABLE}={} {}", Part::Askpass.value(), shell_quote(program));
    format!(
        r#"#!/bin/sh
# Without an argument: the trial of ksproxy. ssh always gives one.
[ "$#" -eq 0 ] && {{ {call}; exit; }}
[ "$SSH_ASKPASS_PROMPT" = none ] && exit 0
{call} "$PPID" "$1" && exit 0
# No answer: the asking ssh is ended, as it would send an empty password.
case "$(ps -ww -o args= -p "$PPID" 2>/dev/null)" in
  ''|*ssh*) [ "$PPID" -gt 1 ] && kill -KILL "$PPID" ;;
esac
exit 1
"#
    )
}

/// Written through a temporary file and a rename, with mode 0700 (`write_file_atomic` gives 0600).
fn write_program(file: &str, text: &str) -> Result<(), String> {
    let suffix = paths::random_hex(6).map_err(|error| error.to_string())?;
    let temporary = format!("{file}.{}.{suffix}.tmp", std::process::id());
    let failed = |step: &'static str| {
        let temporary = temporary.clone();
        move |error: io::Error| system_error(&error, step, &[&temporary])
    };
    let written = (|| {
        let mut options = OpenOptions::new();
        let mut out = options
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&temporary)
            .map_err(failed("open"))?;
        out.write_all(text.as_bytes()).map_err(failed("write"))?;
        out.set_permissions(Permissions::from_mode(0o700))
            .map_err(failed("chmod"))?;
        fs::rename(&temporary, file).map_err(|error| system_error(&error, "rename", &[&temporary, file]))
    })();
    if written.is_err() {
        // The error of the write is the one to give.
        fs::remove_file(&temporary).ok();
    }
    written
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct State {
    pid: Option<u32>,
    asked: bool,
    given: bool,
    error: Option<String>,
    open: usize,
}

/// One login. It has no `Debug`: it holds the value.
struct Login {
    target: String,
    name: String,
    value: String,
    other: Option<Arc<dyn Questions>>,
    token: String,
    state: Mutex<State>,
    ended: watch::Sender<bool>,
    logins: Arc<Mutex<Logins>>,
}

#[derive(Default)]
struct Logins {
    closed: bool,
    by_token: HashMap<String, Arc<Login>>,
}

impl Login {
    fn end(&self) {
        lock(&self.logins).by_token.remove(&self.token);
        // Under the lock of the state: what looks at `ended` with it hands nothing over after the end.
        let _state = lock(&self.state);
        self.ended.send_replace(true);
    }

    fn fail(&self, text: impl Into<String>) {
        lock(&self.state).error.get_or_insert_with(|| text.into());
        self.end();
    }

    /// What the question gets: Ok the answer, Err why the login ends. None when it ended meanwhile.
    async fn answer(&self, request: &Object, gone: Stop) -> Option<Result<Reply, String>> {
        let Some((pid, prompt)) = readable(request) else {
            return Some(Err(CANNOT_SHOW.into()));
        };
        let started = {
            let mut state = lock(&self.state);
            match decide(pid, state.pid, prompt, state.asked) {
                Decision::Refused => return Some(Err(refused_text(&self.name))),
                Decision::Password => {
                    if *self.ended.borrow() {
                        return None;
                    }
                    state.asked = true;
                    return Some(Ok(Reply {
                        text: self.value.clone(),
                        password: true,
                    }));
                }
                Decision::Other => state.pid,
            }
        };
        let Some(other) = &self.other else {
            return Some(Err(RECONNECT_CANNOT.into()));
        };
        let (stopper, stop) = watch::channel(false);
        let question = Question {
            text: prompt,
            target: &self.target,
            jump: started.map(u64::from) != Some(pid),
            stop,
        };
        let mut ended = self.ended.subscribe();
        let mut asking = other.ask(question);
        let mut gone = gone;
        let answered = tokio::select! {
            answered = &mut asking => answered,
            // The question is told, and gives what it then gives.
            () = async { tokio::select! { () = turned(&mut ended) => {}, () = turned(&mut gone) => {} } } => {
                stopper.send_replace(true);
                asking.await
            }
        };
        if *self.ended.borrow() {
            return None;
        }
        Some(match answered {
            Answered::Failed(why) => Err(why),
            // Enter alone at a password question, of a jump, is no answer: no empty password is ever sent.
            Answered::Text(text) if fits_one_line(&text) && !(text.is_empty() && is_password_question(prompt)) => {
                Ok(Reply { text, password: false })
            }
            Answered::Text(_) | Answered::Nothing => Err(NOT_ANSWERED.into()),
        })
    }
}

/// An answer for the helper. It has no `Debug`: it can be the password.
struct Reply {
    text: String,
    /// The saved password: `given` is set once it was handed over.
    password: bool,
}

/// Waits until the flag is true, or its sender is gone.
async fn turned(flag: &mut Stop) {
    flag.wait_for(|on| *on).await.ok();
}

/// The request of one line: an object with a token that is a text, and that token.
fn request_of(line: &str) -> Option<(Object, String)> {
    let request = js::parse(line).ok()?.as_object()?.clone();
    let token = request.get("token")?.as_str()?.to_owned();
    Some((request, token))
}

/// The pid and the text of exactly `{ token, pid, prompt }`: the only question that can be shown.
fn readable(request: &Object) -> Option<(u64, &str)> {
    const MAX_SAFE: f64 = 9_007_199_254_740_991.0;
    let pid = request.get("pid")?.as_f64()?;
    let whole = request.len() == 3 && pid.fract() == 0.0 && (1.0..=MAX_SAFE).contains(&pid);
    // A whole number from 1 to 2^53 fits.
    whole.then_some((pid as u64, request.get("prompt")?.as_str()?))
}

/// What the server is made of.
pub struct ServerOptions<'a> {
    pub env: &'a Env,
    pub session_dir: &'a str,
    /// The time for the one line of a connection, and for its end after the answer.
    pub request_timeout: Duration,
    /// The program file of ksproxy that runs as the helper; None is this one.
    pub program: Option<&'a str>,
}

impl<'a> ServerOptions<'a> {
    pub fn new(env: &'a Env, session_dir: &'a str) -> Self {
        ServerOptions {
            env,
            session_dir,
            request_timeout: Duration::from_millis(5000),
            program: None,
        }
    }
}

/// The helper of one start, or of one doctor run of a project (`askpassServer`).
pub struct AskpassServer {
    socket: String,
    program: String,
    env: Env,
    logins: Arc<Mutex<Logins>>,
    /// Turns true at the close: no connection is taken any more, and the open ones are dropped.
    closing: watch::Sender<bool>,
    /// How many connections are open.
    open: Arc<watch::Sender<usize>>,
    listening: Mutex<Option<JoinHandle<()>>>,
    removed: AtomicBool,
}

fn remove(file: &str) {
    // A file that is not there is as good.
    fs::remove_file(file).ok();
}

/// The words of Node for a socket that cannot be made; it takes a missing folder for one that may not be used.
pub(crate) fn listen_error(error: io::Error, socket: &str) -> String {
    let missing = error.raw_os_error() == Some(libc::ENOENT);
    let error = if missing {
        io::Error::from_raw_os_error(libc::EACCES)
    } else {
        error
    };
    let told = system_error(&error, "listen", &[]);
    format!("listen {} {socket}", told.strip_suffix(", listen").unwrap_or(&told))
}

impl AskpassServer {
    /// The socket folder and the session folder must exist; the socket gets mode 0600 and the program file 0700.
    pub fn open(options: ServerOptions<'_>) -> Result<AskpassServer, String> {
        let socket = paths::ask_socket_path(options.env)?;
        let program = js::path::join(&[options.session_dir, ASK_PROGRAM_NAME]);
        let own = match options.program {
            Some(own) => own.to_owned(),
            None => {
                let own = std::env::current_exe().map_err(|error| system_error(&error, "readlink", &[]))?;
                own.to_str().ok_or("the path of ksproxy is not UTF-8")?.to_owned()
            }
        };
        remove(&socket);
        let listener = UnixListener::bind(&socket).map_err(|error| listen_error(error, &socket))?;
        let made = fs::set_permissions(&socket, Permissions::from_mode(0o600))
            .map_err(|error| system_error(&error, "chmod", &[&socket]))
            .and_then(|()| write_program(&program, &program_text(&own)));
        if let Err(why) = made {
            drop(listener);
            remove(&socket);
            return Err(why);
        }
        let logins = Arc::new(Mutex::new(Logins::default()));
        let (closing, closed) = watch::channel(false);
        let open = Arc::new(watch::channel(0).0);
        let listening = tokio::spawn(accept(
            listener,
            Serving {
                logins: logins.clone(),
                closed,
                open: open.clone(),
                limit: options.request_timeout,
            },
        ));
        Ok(AskpassServer {
            socket,
            program,
            env: options.env.clone(),
            logins,
            closing,
            open,
            listening: Mutex::new(Some(listening)),
            removed: AtomicBool::new(false),
        })
    }

    pub fn socket(&self) -> &str {
        &self.socket
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    /// One login of `target` with the secret `name`. `other` answers the other questions of ssh; None at a reconnect,
    /// where only the password question can be answered.
    pub fn login(
        &self,
        target: &str,
        name: &str,
        value: &str,
        other: Option<Arc<dyn Questions>>,
    ) -> Result<Box<dyn AskLogin>, String> {
        if lock(&self.logins).closed {
            return Err("the ssh helper is closed".into());
        }
        if value.is_empty() {
            return Err(format!("{name} is not set"));
        }
        if let Some(problem) = ssh_password_problem(name, value) {
            return Err(problem);
        }
        let token = paths::random_hex(32).map_err(|error| system_error(&error, "read", &["/dev/urandom"]))?;
        let mut env = self.env.clone();
        env.remove("SSH_ASKPASS_PROMPT");
        env.extend(
            [
                ("SSH_ASKPASS", self.program.as_str()),
                ("SSH_ASKPASS_REQUIRE", "force"),
                ("KSPROXY_ASK_SOCKET", &self.socket),
                ("KSPROXY_ASK_TOKEN", &token),
            ]
            .map(|(name, value)| (name.to_owned(), value.to_owned())),
        );
        let login = Arc::new(Login {
            target: target.into(),
            name: name.into(),
            value: value.into(),
            other,
            token: token.clone(),
            state: Mutex::default(),
            ended: watch::channel(false).0,
            logins: self.logins.clone(),
        });
        lock(&self.logins).by_token.insert(token, login.clone());
        Ok(Box::new(Running {
            login,
            program: self.program.clone(),
            env,
        }))
    }

    /// Ends every login that runs, and takes no login and no connection from now on; false when that was done before.
    fn shut(&self) -> bool {
        let running: Vec<Arc<Login>> = {
            let mut logins = lock(&self.logins);
            if std::mem::replace(&mut logins.closed, true) {
                return false;
            }
            logins.by_token.values().cloned().collect()
        };
        for login in running {
            login.end();
        }
        self.closing.send_replace(true);
        true
    }

    /// Removes both files, once: the next helper has files of the same names.
    fn remove_files(&self) {
        if !self.removed.swap(true, Ordering::SeqCst) {
            remove(&self.socket);
            remove(&self.program);
        }
    }

    /// Ends every login that runs, then closes the socket, then removes the program file.
    pub async fn close(&self) {
        if !self.shut() {
            return;
        }
        let listening = lock(&self.listening).take();
        if let Some(listening) = listening {
            listening.await.ok();
        }
        // The sender is here, so the wait ends only with the last connection.
        self.open.subscribe().wait_for(|open| *open == 0).await.ok();
        self.remove_files();
    }
}

/// A helper that is dropped without its close, or in the middle of it, leaves no login and no file.
impl Drop for AskpassServer {
    fn drop(&mut self) {
        self.shut();
        self.remove_files();
    }
}

/// The login that `open_master` gets. It has no `Debug`: it leads to the value.
struct Running {
    login: Arc<Login>,
    program: String,
    env: Env,
}

/// A login that is given up, as with an open that is dropped, ends as one whose ssh ended.
impl Drop for Running {
    fn drop(&mut self) {
        self.login.end();
    }
}

impl AskLogin for Running {
    fn name(&self) -> &str {
        &self.login.name
    }

    fn program(&self) -> &str {
        &self.program
    }

    fn env(&self) -> &Env {
        &self.env
    }

    fn started(&self, pid: u32) {
        lock(&self.login.state).pid = Some(pid);
    }

    fn stop(&self) -> Stop {
        self.login.ended.subscribe()
    }

    fn result(&self) -> AskResult {
        let state = lock(&self.login.state);
        AskResult {
            asked: state.asked,
            given: state.given,
            error: state.error.clone(),
        }
    }

    fn question_open(&self) -> bool {
        lock(&self.login.state).open > 0
    }

    fn end(&self) {
        self.login.end();
    }
}

/// What a connection needs of the server.
#[derive(Clone)]
struct Serving {
    logins: Arc<Mutex<Logins>>,
    closed: Stop,
    open: Arc<watch::Sender<usize>>,
    limit: Duration,
}

async fn accept(listener: UnixListener, mut serving: Serving) {
    loop {
        let accepted = tokio::select! {
            biased;
            () = turned(&mut serving.closed) => return,
            accepted = listener.accept() => accepted,
        };
        let Ok((stream, _)) = accepted else {
            // Such as no free file descriptor: the next try must not turn in circles.
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        };
        if *serving.open.borrow() >= MAX_ASK_CONNECTIONS {
            continue;
        }
        serving.open.send_modify(|open| *open += 1);
        let connection = Connection {
            stream,
            open: serving.open.clone(),
        };
        tokio::spawn(serve(connection, serving.clone()));
    }
}

/// One open connection; it counts until it is dropped.
struct Connection {
    stream: UnixStream,
    open: Arc<watch::Sender<usize>>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.open.send_modify(|open| *open -= 1);
    }
}

impl Connection {
    /// The one line, or None when the connection ends or the line is too long before it.
    async fn line(&mut self) -> Option<String> {
        let mut read = Vec::new();
        loop {
            if self.stream.read_buf(&mut read).await.ok()? == 0 {
                return None;
            }
            if let Some(line) = whole_line(&read, MAX_ASK_LINE_BYTES).ok()? {
                return Some(line);
            }
        }
    }

    /// Reads and drops what comes until the other side ends it.
    async fn drained(&mut self) {
        let mut rest = [0u8; 1024];
        while matches!(self.stream.read(&mut rest).await, Ok(1..)) {}
    }

    /// Hands the answer to the socket. `handed` runs before the helper can have read the end of it, under the lock that
    /// `result` takes: an ssh that ended because of the answer is always seen to have got it. False: the login ended
    /// before, and nothing was handed over.
    async fn write(&self, line: &[u8], login: &Login, password: bool) -> io::Result<bool> {
        let mut rest = line;
        loop {
            self.stream.writable().await?;
            let mut state = lock(&login.state);
            if *login.ended.borrow() {
                return Ok(false);
            }
            match self.stream.try_write(rest) {
                Ok(written) => rest = rest.get(written..).unwrap_or_default(),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                Err(error) => return Err(error),
            }
            if rest.is_empty() {
                state.given |= password;
                return Ok(true);
            }
        }
    }
}

/// One connection: one line within the limit, then the login of its token answers it. Anything else, a wrong token too,
/// closes it and says nothing.
async fn serve(mut connection: Connection, mut serving: Serving) {
    let deadline = Instant::now() + serving.limit;
    let line = tokio::select! {
        biased;
        () = turned(&mut serving.closed) => return,
        line = connection.line() => line,
        () = sleep_until(deadline) => return,
    };
    let Some((request, token)) = line.as_deref().and_then(request_of) else {
        return;
    };
    let login = lock(&serving.logins).by_token.get(&token).cloned();
    let Some(login) = login else {
        return;
    };
    // A question is open from its line until it was answered or refused.
    lock(&login.state).open += 1;
    let (gone, is_gone) = watch::channel(false);
    let mut answering = std::pin::pin!(caught(login.answer(&request, is_gone)));
    let mut connection = Some(connection);
    let answer = loop {
        let Some(open) = &mut connection else {
            break answering.await;
        };
        tokio::select! {
            biased;
            answer = &mut answering => break answer,
            // The helper went away, or the server closes: the question is stopped, and what it gives finds no reader.
            () = async { tokio::select! { () = open.drained() => {}, () = turned(&mut serving.closed) => {} } } => {
                connection = None;
                gone.send_replace(true);
            }
        }
    };
    lock(&login.state).open -= 1;
    let reply = match answer {
        // The question itself is at fault: this login ends, and the next one is answered.
        Err(Panicked) => return login.fail(HELPER_NO_ANSWER),
        Ok(None) => return,
        Ok(Some(Err(why))) => return login.fail(why),
        Ok(Some(Ok(reply))) => reply,
    };
    let line = format!("{}\n", js::stringify(&json!({ "answer": reply.text })));
    let Some(mut connection) = connection else {
        return login.fail(HELPER_NO_ANSWER);
    };
    let late = Instant::now() + serving.limit;
    let handed = tokio::select! {
        handed = connection.write(line.as_bytes(), &login, reply.password) => handed.ok(),
        () = sleep_until(late) => None,
        () = turned(&mut serving.closed) => None,
    };
    match handed {
        Some(true) => {}
        Some(false) => return,
        None => return login.fail(HELPER_NO_ANSWER),
    }
    connection.stream.shutdown().await.ok();
    // A client that does not close its side is dropped.
    tokio::select! {
        () = connection.drained() => {}
        () = sleep_until(late) => {}
        () = turned(&mut serving.closed) => {}
    }
}
