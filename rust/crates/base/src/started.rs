//! src/started.js: the programs that this ksproxy started, so that none stays when it ends. While a program runs, it is
//! in the list of this process, one file started/PID-RANDOM.json in the root state folder. What a ksproxy that was
//! killed could not end is ended by the next start, doctor or portforward, of any project (`end_leftovers`). The list
//! holds no argument, environment or credential, and the Node version reads and writes the same files.
//!
//! Rust has no `process.on('exit')` and no count of the listeners of a signal, so:
//! - the program holds the guard of `open_list` and leaves only by returning from `main` or through `exit`;
//! - a part that listens for SIGINT, SIGTERM or SIGHUP itself holds a `Claim` while it does.

use crate::js::{self, path};
use crate::paths::{ensure_dir, random_hex, root_state_dir, write_file_atomic};
use crate::session::{
    self, born_of, command_line, holds_socket, is_live, is_proxy_command, kill, machine_mark, pid_alive, pid_gone,
    pid_of, process_start_time,
};
use crate::text::sanitize_for_terminal;
use crate::{Env, Object};
use serde_json::Value;
use std::io::{self, Read};
use std::os::fd::IntoRawFd;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const FOLDER: &str = "started";
const VERSION: u64 = 1;
// The same margin for a start time as `session::is_live`.
const START_MS: f64 = 5000.0;
const LOOK: Duration = Duration::from_millis(50);
// A list of another computer or container is removed, with no signal, once its file is this old: a reboot gives a new
// mark too, and its programs are gone then.
const OTHER: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const GRACE: Duration = Duration::from_millis(2000);

/// What `noted` keeps of a program.
pub struct Program<'a> {
    pub program: &'a str,
    /// It leads a process group.
    pub group: bool,
    /// The time of the spawn in milliseconds; None is now.
    pub started_at: Option<u64>,
    /// The socket path of a shared ssh connection.
    pub socket: Option<&'a str>,
}

/// The list of one process. The program has one (`open_list`); a test makes its own.
pub struct List {
    held: Mutex<Held>,
}

struct Held {
    file: String,
    pid: i32,
    born: Option<String>,
    started: Option<i64>,
    programs: Vec<(u64, Value)>,
    next: u64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl List {
    /// The list of the process `pid`, in the root state folder of `env`. No file is written before the first program.
    pub fn open(env: &Env, pid: i32) -> List {
        let file = list_name(&path::join(&[&root_state_dir(env), FOLDER]), pid);
        List {
            held: Mutex::new(Held {
                file,
                pid,
                born: born_of(pid),
                started: None,
                programs: Vec::new(),
                next: 0,
            }),
        }
    }

    /// Notes that the program `pid` was started. Gives the number to `forget` it by.
    pub fn noted(&self, pid: i32, program: &Program) -> u64 {
        let started_at = program.started_at.unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_millis() as u64)
        });
        let mut record = Object::new();
        record.insert("pid".into(), pid.into());
        record.insert("startedAt".into(), started_at.into());
        if let Some(born) = born_of(pid) {
            record.insert("born".into(), born.into());
        }
        record.insert("program".into(), path::basename(program.program, None).into());
        record.insert("group".into(), program.group.into());
        if let Some(socket) = program.socket {
            record.insert("socket".into(), socket.into());
        }
        let mut held = lock(&self.held);
        held.next += 1;
        let id = held.next;
        held.programs.push((id, record.into()));
        held.save();
        id
    }

    /// The program is gone.
    pub fn forget(&self, id: u64) {
        let mut held = lock(&self.held);
        let before = held.programs.len();
        held.programs.retain(|(other, _)| *other != id);
        if held.programs.len() != before {
            held.save();
        }
    }

    /// SIGKILL to each program that is still in the list. A shared ssh connection is no child of this process, so it
    /// is signalled only while its command line holds its socket path.
    pub fn end(&self) {
        let mut held = lock(&self.held);
        for (_, program) in held.programs.drain(..).collect::<Vec<_>>() {
            let Some(pid) = program.get("pid").and_then(pid_of) else {
                continue;
            };
            let socket = program.get("socket").and_then(Value::as_str);
            if socket.is_some_and(|socket| !holds_socket(command_line(pid).as_deref(), socket)) {
                continue;
            }
            // One that ended meanwhile is passed over.
            kill(target_of(pid, &program), libc::SIGKILL).ok();
        }
        held.save();
    }
}

impl Held {
    // Writes the list, or removes its file when no program is in it. A failure never breaks a call: the programs are
    // still ended by this process; only a killed one would leave them.
    fn save(&mut self) {
        if self.programs.is_empty() {
            std::fs::remove_file(&self.file).ok();
            return;
        }
        watch_signals();
        if self.born.is_none() && self.started.is_none() {
            self.started = process_start_time(self.pid);
        }
        let programs: Vec<Value> = self.programs.iter().map(|(_, program)| program.clone()).collect();
        if ensure_dir(&path::dirname(&self.file)).is_ok() {
            write_list(&self.file, self.pid, self.born.as_deref(), self.started, programs).ok();
        }
    }
}

// The list of this process.
static LIST: Mutex<Option<Arc<List>>> = Mutex::new(None);

/// Opens the list of this process. When the guard goes, what is in the list is ended.
pub fn open_list(env: &Env) -> Guard {
    remember_terminal();
    let pid = i32::try_from(std::process::id()).unwrap_or_default();
    *lock(&LIST) = Some(Arc::new(List::open(env, pid)));
    Guard
}

pub struct Guard;

impl Drop for Guard {
    fn drop(&mut self) {
        end_listed();
    }
}

/// `process.exit`: ends the listed programs first.
pub fn exit(code: i32) -> ! {
    end_listed();
    std::process::exit(code)
}

/// A program in the list of this process.
#[must_use = "a program stays listed until `forget`"]
pub struct Noted(Option<u64>);

impl Noted {
    /// The program is gone.
    pub fn forget(self) {
        let list = lock(&LIST).clone();
        if let (Some(list), Some(id)) = (list, self.0) {
            list.forget(id);
        }
    }
}

/// Notes a program in the list of this process. Without a list, or without a pid (a spawn that failed), nothing is noted.
pub fn noted(pid: Option<u32>, program: &Program) -> Noted {
    let list = lock(&LIST).clone();
    let pid = pid.and_then(|pid| i32::try_from(pid).ok());
    Noted(list.zip(pid).map(|(list, pid)| list.noted(pid, program)))
}

/// Ends what is in the list of this process, and closes the list.
pub fn end_listed() {
    let list = lock(&LIST).take();
    if let Some(list) = list {
        list.end();
    }
}

/// Held by a part while it listens for the stop signals itself, so that the list leaves them to it.
pub struct Claim;

static CLAIMS: AtomicUsize = AtomicUsize::new(0);

impl Claim {
    pub fn new() -> Claim {
        CLAIMS.fetch_add(1, Ordering::SeqCst);
        Claim
    }
}

impl Default for Claim {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        CLAIMS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Ends what each ksproxy that is gone left, of every project, and gives the lines to show. A call waits until the one
/// before it in this process has ended, so that nothing opens while the programs of an earlier run still run.
pub async fn end_leftovers(env: &Env, pid: i32, grace: Option<Duration>) -> Vec<String> {
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _turn = TURN.lock().await;
    let env = env.clone();
    let grace = grace.unwrap_or(GRACE);
    tokio::task::spawn_blocking(move || end_each(&env, pid, grace))
        .await
        .unwrap_or_default()
}

fn mark_here() -> &'static str {
    static MARK: OnceLock<String> = OnceLock::new();
    MARK.get_or_init(machine_mark)
}

fn list_name(dir: &str, pid: i32) -> String {
    // Without random bytes the name is the same for a pid; its file is then written over by its own process only.
    let random = random_hex(4).unwrap_or_else(|_| "00000000".into());
    path::join(&[dir, &format!("{pid}-{random}.json")])
}

// What is signalled for a program: its process group when it leads one, else the program alone.
fn target_of(pid: i32, record: &Value) -> i32 {
    if record.get("group") == Some(&Value::Bool(true)) {
        -pid
    } else {
        pid
    }
}

fn write_list(file: &str, pid: i32, born: Option<&str>, started: Option<i64>, programs: Vec<Value>) -> io::Result<()> {
    let mut list = Object::new();
    list.insert("version".into(), VERSION.into());
    list.insert("mark".into(), mark_here().into());
    list.insert("pid".into(), pid.into());
    list.insert("processStartedAt".into(), started.into());
    if let Some(born) = born {
        list.insert("born".into(), born.into());
    }
    list.insert("programs".into(), programs.into());
    let text = format!("{}\n", js::stringify(&list.into()));
    write_file_atomic(file, text.as_bytes(), || true).map(drop)
}

fn ps(args: &[&str]) -> Option<String> {
    let (code, out) = session::ps(args)?;
    (code == Some(0)).then(|| String::from_utf8_lossy(&out).into_owned())
}

// The process group and the state of a process.
fn row(pid: i32) -> Option<(i32, String)> {
    let out = ps(&["-o", "pgid=", "-o", "stat=", "-p", &pid.to_string()])?;
    let mut words = out.split_whitespace();
    Some((words.next()?.parse().ok()?, words.next().unwrap_or_default().to_owned()))
}

// A zombie ended: its parent has not asked for it yet.
fn ended(stat: &str) -> bool {
    stat.starts_with('Z')
}

// The proof, before each signal, that the number of a program of an earlier run is still that program, as the system
// gives a number to another program again: its born is the same, or without one its start time fits, and a group leader
// still leads its group; a program without a group is a kubectl proxy by its command line, or a shared ssh connection
// that holds its socket path.
fn proven(pid: i32, record: &Value) -> bool {
    match record.get("born").and_then(Value::as_str) {
        Some(born) => {
            if born_of(pid).as_deref() != Some(born) {
                return false;
            }
        }
        None => {
            let Some(at) = record.get("startedAt").and_then(Value::as_f64) else {
                return false;
            };
            if process_start_time(pid).is_none_or(|started| (started as f64 - at).abs() > START_MS) {
                return false;
            }
        }
    }
    if record.get("group") == Some(&Value::Bool(true)) {
        return row(pid).is_some_and(|(group, stat)| group == pid && !ended(&stat));
    }
    let command = command_line(pid);
    if let Some(socket) = record.get("socket") {
        let socket = socket.as_str().map_or_else(|| socket.to_string(), Into::into);
        return holds_socket(command.as_deref(), &socket);
    }
    command.is_some_and(|command| is_proxy_command(&command, record.get("program").and_then(Value::as_str)))
}

fn named(name: &str, pid: i32) -> String {
    format!("{} (pid {pid})", sanitize_for_terminal(name))
}

// The programs that still run in the group of a leader that is gone.
fn helpers_of(pid: i32, record: &Value) -> Vec<String> {
    if record.get("group") != Some(&Value::Bool(true)) {
        return Vec::new();
    }
    if !pid_gone(pid) && !row(pid).is_some_and(|(_, stat)| ended(&stat)) {
        return Vec::new();
    }
    let out = ps(&["-A", "-o", "pid=", "-o", "pgid=", "-o", "stat=", "-o", "comm="]).unwrap_or_default();
    let member = |line: &str| {
        let mut words = line.split_whitespace();
        let (member, group, stat) = (words.next()?, words.next()?, words.next()?);
        let name = words.collect::<Vec<_>>().join(" ");
        (group.parse() == Ok(pid) && !ended(stat))
            .then(|| Some(named(&path::basename(&name, None), member.parse().ok()?)))?
    };
    out.lines().filter_map(member).collect()
}

// What became of one program: whether a signal reached it, and what stays of its group after its leader is gone.
struct Ended {
    sent: Option<String>,
    helpers: Vec<String>,
}

// Ends one program of an earlier run: SIGTERM, up to the grace, SIGKILL, each only with the proof.
fn end_program(pid: i32, record: &Value, grace: Duration) -> Ended {
    let target = target_of(pid, record);
    let program = record.get("program").and_then(Value::as_str).unwrap_or_default();
    let sent = (proven(pid, record) && kill(target, libc::SIGTERM).is_ok()).then(|| named(program, pid));
    if sent.is_some() {
        let deadline = Instant::now() + grace;
        while kill(target, 0).is_ok() && Instant::now() < deadline {
            std::thread::sleep(LOOK);
        }
        if kill(target, 0).is_ok() && proven(pid, record) {
            kill(target, libc::SIGKILL).ok();
            return Ended {
                sent,
                helpers: Vec::new(),
            };
        }
    }
    Ended {
        sent,
        helpers: helpers_of(pid, record),
    }
}

// A record of a list that may be signalled at all: never the first process, a group of a number below 2, or this one.
fn usable(record: &Value, own: i32) -> Option<i32> {
    let pid = record.get("pid").and_then(pid_of)?;
    let named = record.get("program").is_some_and(Value::is_string);
    let this = i32::try_from(std::process::id()) == Ok(pid);
    (pid > 1 && !this && pid != own && named).then_some(pid)
}

// Whether the owner of a list of this machine runs.
fn owner_lives(found: &Value) -> bool {
    match found.get("born").and_then(Value::as_str) {
        Some(born) => found
            .get("pid")
            .and_then(pid_of)
            .is_some_and(|pid| pid_alive(pid) && born_of(pid).as_deref() == Some(born)),
        None => is_live(found),
    }
}

// Takes the list in `file` over for `pid` when its owner is gone: its programs are written into a new list of this
// process, and then the old file is removed. Of two processes that take over the same list, the one whose removal
// succeeds has it; the other one removes its own file again. A clean-up that is killed is done by the next one. A file
// that is no list is removed; one of another version is left alone, and one of another mark too, until it is old.
fn take_over(file: &str, pid: i32) -> Option<(String, Vec<Value>)> {
    let text = std::fs::read(file).ok()?;
    let found: Value = js::parse(&String::from_utf8_lossy(&text)).unwrap_or(Value::Null);
    let version = found.get("version");
    if version.is_some_and(|version| version.as_f64() != Some(VERSION as f64)) {
        return None;
    }
    let Some(programs) = version.and(found.get("programs")).and_then(Value::as_array) else {
        std::fs::remove_file(file).ok();
        return None;
    };
    if found.get("mark").and_then(Value::as_str) != Some(mark_here()) {
        let age = std::fs::metadata(file).ok()?.modified().ok()?.elapsed().ok()?;
        if age > OTHER {
            std::fs::remove_file(file).ok();
        }
        return None;
    }
    if owner_lives(&found) {
        return None;
    }
    let own = list_name(&path::dirname(file), pid);
    let born = born_of(pid);
    let started = if born.is_none() { process_start_time(pid) } else { None };
    write_list(&own, pid, born.as_deref(), started, programs.clone()).ok()?;
    if std::fs::remove_file(file).is_err() {
        std::fs::remove_file(own).ok();
        return None;
    }
    Some((own, programs.clone()))
}

// /^\d+-[0-9a-f]{8}\.json$/
fn is_list_name(name: &str) -> bool {
    name.strip_suffix(".json")
        .and_then(|name| name.split_once('-'))
        .is_some_and(|(pid, random)| {
            !pid.is_empty()
                && pid.bytes().all(|b| b.is_ascii_digit())
                && random.len() == 8
                && random.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

// One look at the lists: those of a ksproxy that is gone are taken over, their programs ended at the same time, and the
// new lists removed. A program that two lists name, as a clean-up that was killed while it took one over leaves them, is
// ended once.
fn end_each(env: &Env, own: i32, grace: Duration) -> Vec<String> {
    let dir = path::join(&[&root_state_dir(env), FOLDER]);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    let mut files = Vec::new();
    let mut programs: Vec<(String, i32, Value)> = Vec::new();
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let file = path::join(&[&dir, &name]);
        if is_list_name(&name) {
            let Some((taken, found)) = take_over(&file, own) else {
                continue;
            };
            files.push(taken);
            for record in found {
                let Some(pid) = usable(&record, own) else {
                    continue;
                };
                let since = record
                    .get("born")
                    .or_else(|| record.get("startedAt"))
                    .map(ToString::to_string);
                let key = format!("{pid} {}", since.unwrap_or_default());
                match programs.iter_mut().find(|(other, ..)| *other == key) {
                    Some(same) => same.2 = record,
                    None => programs.push((key, pid, record)),
                }
            }
        } else if name.ends_with(".tmp") {
            // What a ksproxy that was killed while it wrote its list left.
            let writer = name
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|digits| digits.parse().ok());
            if !writer.is_some_and(pid_alive) {
                std::fs::remove_file(file).ok();
            }
        }
    }
    let results: Vec<Ended> = std::thread::scope(|scope| {
        let running: Vec<_> = programs
            .iter()
            .map(|(_, pid, record)| scope.spawn(move || end_program(*pid, record, grace)))
            .collect();
        running.into_iter().filter_map(|one| one.join().ok()).collect()
    });
    for file in files {
        std::fs::remove_file(file).ok();
    }
    let stopped: Vec<&str> = results.iter().filter_map(|result| result.sent.as_deref()).collect();
    let mut lines = Vec::new();
    if !stopped.is_empty() {
        let noun = if stopped.len() == 1 { "program" } else { "programs" };
        lines.push(format!(
            "ended {} {noun} that an earlier run left: {}",
            stopped.len(),
            stopped.join(", ")
        ));
    }
    for result in &results {
        if !result.helpers.is_empty() {
            lines.push(format!(
                "WARN a helper of an earlier run may still run: {}",
                result.helpers.join(", ")
            ));
        }
    }
    lines
}

const SIGNALS: [i32; 3] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP];
// Where the handler writes the number of a signal; -1 before there is a reader.
static PIPE: AtomicI32 = AtomicI32::new(-1);
// The settings of the terminal before any question for a hidden value.
static TERMINAL: OnceLock<libc::termios> = OnceLock::new();

fn remember_terminal() {
    // SAFETY: termios is a plain C struct that tcgetattr fills; all zeros is a value of it.
    let mut settings: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: tcgetattr writes into the struct that the pointer names, and fails for what is no terminal.
    if unsafe { libc::tcgetattr(0, &raw mut settings) } == 0 {
        TERMINAL.set(settings).ok();
    }
}

// Takes the terminal out of raw mode, which a question for a hidden value leaves on until it is answered.
fn raw_off() {
    let Some(before) = TERMINAL.get() else {
        return;
    };
    // SAFETY: as in remember_terminal.
    let mut now: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: the pointers name a whole struct each, which tcgetattr writes and tcsetattr only reads.
    unsafe {
        if libc::tcgetattr(0, &raw mut now) == 0
            && now.c_lflag & libc::ICANON == 0
            && before.c_lflag & libc::ICANON != 0
        {
            libc::tcsetattr(0, libc::TCSADRAIN, before);
        }
    }
}

extern "C" fn heard(signal: libc::c_int) {
    let byte = signal as u8;
    // SAFETY: write is safe in a signal handler, and reads the one byte that lives until it returns.
    unsafe { libc::write(PIPE.load(Ordering::Relaxed), (&raw const byte).cast(), 1) };
}

// From the first listed program on: a stop signal that no part claims ends the programs and the raw mode of the
// terminal, and is then sent again, so that the process ends by it. A signal that has a handler or is ignored already
// is left as it is.
fn watch_signals() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let Ok((mut reader, writer)) = io::pipe() else {
            return;
        };
        PIPE.store(writer.into_raw_fd(), Ordering::Relaxed);
        let listen = std::thread::Builder::new().spawn(move || {
            let mut byte = [0u8];
            while reader.read_exact(&mut byte).is_ok() {
                if CLAIMS.load(Ordering::SeqCst) > 0 {
                    continue;
                }
                end_listed();
                raw_off();
                // Only now, so that the signal that is sent again ends the process.
                set_handler(i32::from(byte[0]), libc::SIG_DFL);
                if let Ok(own) = i32::try_from(std::process::id()) {
                    kill(own, i32::from(byte[0])).ok();
                }
            }
        });
        if listen.is_err() {
            return;
        }
        for signal in SIGNALS {
            // SAFETY: with no new action, sigaction only writes the current one into a struct of zeros.
            let current = unsafe {
                let mut current: libc::sigaction = std::mem::zeroed();
                libc::sigaction(signal, std::ptr::null(), &raw mut current);
                current.sa_sigaction
            };
            if current == libc::SIG_DFL {
                set_handler(signal, heard as extern "C" fn(libc::c_int) as libc::sighandler_t);
            }
        }
    });
}

fn set_handler(signal: i32, handler: libc::sighandler_t) {
    // SAFETY: a struct of zeros is an empty sigaction; its handler is SIG_DFL or `heard`, which only writes a byte.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handler;
        action.sa_flags = libc::SA_RESTART;
        libc::sigaction(signal, &raw const action, std::ptr::null_mut());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::{Child, Command, Stdio};

    fn new_env(name: &str) -> Env {
        let dir = std::env::temp_dir().join(format!("ksp-started-{}-{name}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        Env::from([("KSPROXY_STATE_DIR".into(), dir.join("st").to_str().unwrap().into())])
    }

    fn folder(env: &Env) -> String {
        format!("{}/started", env["KSPROXY_STATE_DIR"])
    }

    fn files(env: &Env) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder(env))
            .map(|dir| dir.map(|e| e.unwrap().file_name().into_string().unwrap()).collect())
            .unwrap_or_default();
        names.sort();
        names
    }

    fn read(env: &Env, name: &str) -> Value {
        js::parse(&std::fs::read_to_string(format!("{}/{name}", folder(env))).unwrap()).unwrap()
    }

    fn me() -> i32 {
        std::process::id() as i32
    }

    /// Programs of a test, killed when it ends.
    #[derive(Default)]
    struct Programs(Vec<Child>);

    impl Programs {
        /// A program that waits, by the end of its command line `words`.
        fn sleeper(&mut self, group: bool, ignore: bool, words: &[&str]) -> i32 {
            let trap = if ignore { "trap '' TERM; " } else { "" };
            // The shell waits for a line that never comes, so it has no child that could stay behind.
            let script = format!("{trap}echo up; read line");
            let mut command = Command::new("/bin/sh");
            command
                .args(["-c", &script, "sh"])
                .args(words)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            if group {
                command.process_group(0);
            }
            let mut child = command.spawn().unwrap();
            let mut up = [0u8; 3];
            std::io::Read::read_exact(child.stdout.as_mut().unwrap(), &mut up).unwrap();
            let pid = child.id() as i32;
            self.0.push(child);
            pid
        }

        fn runs(&mut self, pid: i32) -> bool {
            self.0
                .iter_mut()
                .find(|c| c.id() as i32 == pid)
                .is_some_and(|c| c.try_wait().unwrap().is_none())
        }

        fn gone(&mut self, pid: i32) -> bool {
            (0..500).any(|_| {
                std::thread::sleep(Duration::from_millis(10));
                !self.runs(pid)
            })
        }
    }

    impl Drop for Programs {
        fn drop(&mut self) {
            for child in &mut self.0 {
                // The whole group where it leads one: its sleep goes too.
                kill(-(child.id() as i32), libc::SIGKILL).ok();
                child.kill().ok();
                child.wait().ok();
            }
        }
    }

    fn dead_pid() -> i32 {
        let mut child = Command::new("true").spawn().unwrap();
        child.wait().unwrap();
        child.id() as i32
    }

    fn entry(pid: i32) -> Value {
        json!({"pid": pid, "startedAt": process_start_time(pid), "program": "sh", "group": true})
    }

    fn with(mut record: Value, more: Value) -> Value {
        record
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        record
    }

    /// The list that a ksproxy which is gone left behind.
    fn leftover_of(env: &Env, owner: i32, text: Option<&str>, programs: &[Value], extra: Value) -> String {
        std::fs::create_dir_all(folder(env)).unwrap();
        let file = format!("{}/{owner}-0a1b2c3d.json", folder(env));
        let list = json!({"version": 1, "mark": machine_mark(), "pid": owner, "processStartedAt": process_start_time(owner), "programs": programs});
        std::fs::write(&file, text.map_or_else(|| with(list, extra).to_string(), Into::into)).unwrap();
        file
    }

    fn leftover(env: &Env, programs: &[Value]) -> String {
        leftover_of(env, dead_pid(), None, programs, json!({}))
    }

    async fn look(env: &Env, grace: u64) -> Vec<String> {
        end_leftovers(env, me(), Some(Duration::from_millis(grace))).await
    }

    fn ended(programs: &str) -> String {
        format!("ended {programs}")
    }

    #[test]
    fn end_listed_without_a_list_answers_as_node() {
        crate::answers::check("started", "endListed", |_| {
            end_listed();
            Ok(crate::answers::undefined())
        });
    }

    // test/started.test.js: the list of this process
    #[test]
    fn the_list_is_written_only_while_a_program_is_in_it() {
        let env = new_env("list");
        let list = List::open(&env, me());
        assert!(!std::path::Path::new(&env["KSPROXY_STATE_DIR"]).exists());
        let one = list.noted(
            4_100_100,
            &Program {
                program: "/usr/local/bin/node",
                group: true,
                started_at: Some(1000),
                socket: None,
            },
        );
        let two = list.noted(
            4_100_200,
            &Program {
                program: "ssh",
                group: false,
                started_at: Some(2000),
                socket: Some("/tmp/x/s/ssh-web1"),
            },
        );
        let name = files(&env).remove(0);
        let (pid, rest) = name.split_once('-').unwrap();
        assert_eq!(pid, me().to_string());
        assert!(
            rest.len() == 13 && rest.ends_with(".json") && rest[..8].bytes().all(|b| b.is_ascii_hexdigit()),
            "{name}"
        );
        let born = born_of(me());
        let mut want = json!({"version": 1, "mark": machine_mark(), "pid": me(),
            "processStartedAt": if born.is_some() { None } else { process_start_time(me()) }});
        if let Some(born) = born {
            want["born"] = born.into();
        }
        want["programs"] = json!([
            {"pid": 4_100_100, "startedAt": 1000, "program": "node", "group": true},
            {"pid": 4_100_200, "startedAt": 2000, "program": "ssh", "group": false, "socket": "/tmp/x/s/ssh-web1"},
        ]);
        // As text: the order of the keys is that of Node.
        assert_eq!(
            std::fs::read_to_string(format!("{}/{name}", folder(&env))).unwrap(),
            format!("{want}\n")
        );
        let mode = |path: String| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(folder(&env)), 0o700);
        assert_eq!(mode(format!("{}/{name}", folder(&env))), 0o600);
        list.forget(one);
        list.forget(one);
        assert_eq!(read(&env, &name)["programs"].as_array().unwrap().len(), 1);
        list.forget(two);
        assert!(files(&env).is_empty());
    }

    // test/started.test.js: a list that cannot be written never breaks the call
    #[test]
    fn a_list_that_cannot_be_written_breaks_nothing() {
        let env = new_env("unwritable");
        std::fs::write(&env["KSPROXY_STATE_DIR"], "a file").unwrap();
        let list = List::open(&env, me());
        let id = list.noted(
            4_100_100,
            &Program {
                program: "node",
                group: true,
                started_at: None,
                socket: None,
            },
        );
        list.forget(id);
        list.end();
        assert_eq!(std::fs::read_to_string(&env["KSPROXY_STATE_DIR"]).unwrap(), "a file");
    }

    // test/started.test.js: endListed
    #[test]
    fn end_kills_what_is_listed() {
        let env = new_env("end");
        let mut programs = Programs::default();
        let list = List::open(&env, me());
        let socket = format!("{}/s/ssh-web1", env["KSPROXY_STATE_DIR"]);
        let led = programs.sleeper(true, false, &[]);
        let alone = programs.sleeper(false, false, &[]);
        let master = programs.sleeper(true, false, &[&format!("ControlPath={socket}")]);
        let other = programs.sleeper(true, false, &[]);
        list.noted(
            led,
            &Program {
                program: "sh",
                group: true,
                started_at: None,
                socket: None,
            },
        );
        list.noted(
            alone,
            &Program {
                program: "sh",
                group: false,
                started_at: None,
                socket: None,
            },
        );
        list.noted(
            master,
            &Program {
                program: "ssh",
                group: false,
                started_at: None,
                socket: Some(&socket),
            },
        );
        // A number that is another program now is left alone.
        list.noted(
            other,
            &Program {
                program: "ssh",
                group: false,
                started_at: None,
                socket: Some(&socket),
            },
        );
        list.end();
        assert!(programs.gone(led) && programs.gone(alone) && programs.gone(master));
        assert!(programs.runs(other));
        assert!(files(&env).is_empty());
    }

    // test/started.test.js: the leftovers of a ksproxy that is gone
    #[tokio::test]
    async fn leftovers_are_ended_and_said_in_one_line() {
        let env = new_env("leftovers");
        let mut programs = Programs::default();
        let one = programs.sleeper(true, false, &[]);
        let two = programs.sleeper(true, true, &[]);
        leftover(&env, &[entry(one), with(entry(two), json!({"program": "a\u{1b}b"}))]);
        assert_eq!(
            look(&env, 300).await,
            [ended(&format!(
                "2 programs that an earlier run left: sh (pid {one}), a\\u001bb (pid {two})"
            ))]
        );
        assert!(programs.gone(one) && programs.gone(two));
        assert!(files(&env).is_empty());
        assert!(look(&env, 300).await.is_empty());
    }

    // test/started.test.js: a kubectl proxy and a shared ssh connection are proved by their command line
    #[tokio::test]
    async fn a_program_without_a_group_is_proved_by_its_command_line() {
        let env = new_env("alone");
        let mut programs = Programs::default();
        let socket = format!("{}/s/ssh-web1", env["KSPROXY_STATE_DIR"]);
        let proxy = programs.sleeper(false, false, &["x", "proxy", "--port=1"]);
        let master = programs.sleeper(false, false, &[&format!("ControlPath={socket}")]);
        let not_proxy = programs.sleeper(false, false, &[]);
        let not_master = programs.sleeper(false, false, &[&format!("ControlPath={socket}x")]);
        leftover(
            &env,
            &[
                with(entry(proxy), json!({"program": "kubectl", "group": false})),
                with(
                    entry(master),
                    json!({"program": "ssh", "group": false, "socket": socket}),
                ),
                with(entry(not_proxy), json!({"program": "kubectl", "group": false})),
                with(
                    entry(not_master),
                    json!({"program": "ssh", "group": false, "socket": socket}),
                ),
            ],
        );
        assert_eq!(
            look(&env, 2000).await,
            [ended(&format!(
                "2 programs that an earlier run left: kubectl (pid {proxy}), ssh (pid {master})"
            ))]
        );
        assert!(programs.gone(proxy) && programs.gone(master));
        assert!(programs.runs(not_proxy) && programs.runs(not_master));
    }

    // test/started.test.js: a live owner; another program now; never the first process or this one
    #[tokio::test]
    async fn what_is_not_proven_is_left_alone() {
        let env = new_env("unproven");
        let mut programs = Programs::default();
        let later = programs.sleeper(true, false, &[]);
        let file = leftover_of(&env, me(), None, &[entry(later)], json!({}));
        let before = std::fs::read_to_string(&file).unwrap();
        assert!(look(&env, 300).await.is_empty(), "a live owner");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        std::fs::remove_file(file).unwrap();

        let member = programs.sleeper(false, false, &[]);
        let start = process_start_time(later).unwrap();
        let own = |pid: i32| json!({"pid": pid, "startedAt": process_start_time(pid), "program": command_line(pid), "group": false});
        leftover(
            &env,
            &[
                with(entry(later), json!({"startedAt": start - 60000})),
                entry(member),
                with(entry(later), json!({"startedAt": null})),
                own(me()),
                own(1),
                json!({"pid": -1, "startedAt": 0, "program": "all", "group": true}),
                json!({"pid": "4", "startedAt": 0, "program": "text", "group": true}),
                Value::Null,
            ],
        );
        assert!(look(&env, 300).await.is_empty());
        assert!(programs.runs(later) && programs.runs(member));
        assert!(files(&env).is_empty());
    }

    // test/started.test.js: a helper of a group whose leader is gone
    #[tokio::test]
    async fn a_helper_of_a_gone_leader_is_said_and_not_ended() {
        let env = new_env("helper");
        let mut leader = Command::new("/bin/sh")
            .args(["-c", "sleep 300 >/dev/null 2>&1 & echo $!"])
            .process_group(0)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = String::new();
        std::io::Read::read_to_string(leader.stdout.as_mut().unwrap(), &mut out).unwrap();
        leader.wait().unwrap();
        let helper: i32 = out.trim_ascii().parse().unwrap();
        leftover(
            &env,
            &[json!({"pid": leader.id(), "startedAt": 0, "program": "sh", "group": true})],
        );
        let lines = look(&env, 300).await;
        let runs = !pid_gone(helper);
        kill(helper, libc::SIGKILL).ok();
        assert_eq!(
            lines,
            [format!(
                "WARN a helper of an earlier run may still run: sleep (pid {helper})"
            )]
        );
        assert!(runs);
        assert!(files(&env).is_empty());
    }

    // test/started.test.js: a broken file, another version, another computer
    #[tokio::test]
    async fn only_a_list_of_this_version_and_machine_is_taken() {
        let env = new_env("broken");
        let mut programs = Programs::default();
        let pid = programs.sleeper(true, false, &[]);
        for text in ["not json", "[]", "null", "{\"version\":1,\"programs\":\"all\"}"] {
            let file = leftover_of(&env, dead_pid(), Some(text), &[], json!({}));
            assert!(look(&env, 300).await.is_empty(), "{text}");
            assert!(!std::path::Path::new(&file).exists(), "{text}");
        }
        let newer = leftover_of(&env, dead_pid(), None, &[entry(pid)], json!({"version": 2}));
        let elsewhere_mark = leftover_of(&env, dead_pid(), None, &[entry(pid)], json!({"mark": "another"}));
        std::fs::write(format!("{}/{}-0a1b2c3d.json.1.ab.tmp", folder(&env), dead_pid()), "").unwrap();
        std::fs::write(format!("{}/{}-0a1b2c3d.json.1.ab.tmp", folder(&env), me()), "").unwrap();
        let elsewhere = format!("{}/elsewhere.json", env["KSPROXY_STATE_DIR"]);
        std::fs::write(
            &elsewhere,
            json!({"version": 1, "pid": dead_pid(), "programs": [entry(pid)]}).to_string(),
        )
        .unwrap();
        std::os::unix::fs::symlink(&elsewhere, format!("{}/1-00000000.json", folder(&env))).unwrap();
        std::fs::create_dir(format!("{}/2-00000000.json", folder(&env))).unwrap();
        assert!(look(&env, 300).await.is_empty());
        assert!(programs.runs(pid));
        assert_eq!(files(&env).len(), 5, "{:?}", files(&env));
        // Old enough, the list of another machine goes, with no signal.
        let old = SystemTime::now() - Duration::from_secs(31 * 24 * 3600);
        std::fs::File::options()
            .write(true)
            .open(&elsewhere_mark)
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert!(look(&env, 300).await.is_empty());
        assert!(programs.runs(pid));
        assert!(!std::path::Path::new(&elsewhere_mark).exists());
        assert!(std::path::Path::new(&newer).exists());
    }

    // test/started.test.js: with a born, a step of the clock changes nothing; another born is another program
    #[tokio::test]
    async fn born_speaks_before_the_start_time() {
        if born_of(me()).is_none() {
            return;
        }
        let env = new_env("born");
        let mut programs = Programs::default();
        let kept = programs.sleeper(true, false, &[]);
        let born = |pid| json!({"born": born_of(pid).unwrap()});
        let off = |pid| process_start_time(pid).unwrap() - 60000;
        let owner = with(born(me()), json!({"processStartedAt": off(me())}));
        leftover_of(&env, me(), None, &[with(entry(kept), born(kept))], owner);
        assert!(look(&env, 300).await.is_empty());
        assert!(programs.runs(kept));
        let env = new_env("born-other");
        leftover(&env, &[with(entry(kept), json!({"born": "1"}))]);
        assert!(look(&env, 300).await.is_empty());
        assert!(programs.runs(kept));
        leftover(
            &env,
            &[with(with(entry(kept), born(kept)), json!({"startedAt": off(kept)}))],
        );
        assert_eq!(look(&env, 2000).await.len(), 1);
        assert!(programs.gone(kept));
        // An owner with another born is gone, though its number runs.
        let other = programs.sleeper(true, false, &[]);
        leftover_of(&env, me(), None, &[entry(other)], json!({"born": "1"}));
        assert_eq!(look(&env, 2000).await.len(), 1);
    }

    // test/started.test.js: taken over before the programs are ended; in two lists ended once; two calls at once
    #[tokio::test(flavor = "multi_thread")]
    async fn a_list_is_taken_over_and_a_program_ended_once() {
        let env = new_env("take");
        let mut programs = Programs::default();
        let pid = programs.sleeper(true, true, &[]);
        let old = leftover(&env, &[entry(pid)]);
        leftover(&env, &[entry(pid)]);
        let first = tokio::spawn({
            let env = env.clone();
            async move { look(&env, 1500).await }
        });
        let taken = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            !std::path::Path::new(&old).exists()
        });
        assert!(taken, "the old list is gone before the programs end");
        let own = files(&env);
        assert!(
            !own.is_empty() && own.iter().all(|name| name.starts_with(&format!("{}-", me()))),
            "{own:?}"
        );
        assert_eq!(read(&env, &own[0])["programs"][0]["pid"], pid);
        let second = look(&env, 300).await;
        assert_eq!(
            first.await.unwrap(),
            [ended(&format!("1 program that an earlier run left: sh (pid {pid})"))]
        );
        assert!(second.is_empty());
        assert!(programs.gone(pid));
        assert!(files(&env).is_empty());
    }

    /// Run by the test below as a process of its own: it lists a program and waits for a signal.
    #[test]
    fn helper_with_a_list() {
        let Ok(how) = std::env::var("KSP_STARTED_HELPER") else {
            return;
        };
        let env: Env = std::env::vars().collect();
        let guard = open_list(&env);
        let _claim = (how == "claimed").then(Claim::new);
        let mut child = Command::new("sleep").arg("300").process_group(0).spawn().unwrap();
        let noted = noted(
            Some(child.id()),
            &Program {
                program: "sleep",
                group: true,
                started_at: None,
                socket: None,
            },
        );
        println!("\npid {}", child.id());
        match how.as_str() {
            "exit" => exit(0),
            "return" => drop(guard),
            "forgot" => noted.forget(),
            _ => {}
        }
        std::thread::sleep(Duration::from_secs(if how == "return" { 0 } else { 20 }));
        child.kill().ok();
        child.wait().ok();
    }

    fn helper(env: &Env, how: &str) -> (Child, i32) {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "started::tests::helper_with_a_list",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .envs(env)
            .env("KSP_STARTED_HELPER", how)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = std::io::BufRead::lines(std::io::BufReader::new(child.stdout.take().unwrap()));
        let pid = lines
            .map(Result::unwrap)
            .find_map(|line| line.strip_prefix("pid ").map(|p| p.parse().unwrap()))
            .unwrap();
        (child, pid)
    }

    fn gone_soon(pid: i32) -> bool {
        (0..500).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            pid_gone(pid) || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.contains(") Z "))
        })
    }

    // test/started.test.js: the end of the process, by exit and by each signal
    #[test]
    fn the_listed_programs_end_with_the_process() {
        for how in ["exit", "return"] {
            let env = new_env(how);
            let (mut child, pid) = helper(&env, how);
            child.wait().unwrap();
            assert!(gone_soon(pid), "{how}");
            assert!(files(&env).is_empty(), "{how}");
        }
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            let env = new_env(&format!("signal-{signal}"));
            let (mut child, pid) = helper(&env, "wait");
            kill(child.id() as i32, signal).unwrap();
            assert_eq!(child.wait().unwrap().signal(), Some(signal));
            assert!(gone_soon(pid), "{signal}");
            assert!(files(&env).is_empty());
        }
    }

    // test/started.test.js: a signal another part hears is left to it; after the last program it still ends the process
    #[test]
    fn a_claimed_signal_is_left_to_its_listener() {
        let env = new_env("claimed");
        let (mut child, pid) = helper(&env, "claimed");
        kill(child.id() as i32, libc::SIGTERM).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(child.try_wait().unwrap().is_none());
        assert!(!pid_gone(pid));
        child.kill().unwrap();
        child.wait().unwrap();
        kill(pid, libc::SIGKILL).ok();
        let (mut child, pid) = helper(&new_env("forgot"), "forgot");
        std::thread::sleep(Duration::from_millis(100));
        kill(child.id() as i32, libc::SIGTERM).unwrap();
        assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGTERM));
        kill(pid, libc::SIGKILL).ok();
    }
}
