//! Folders, stand-in programs and the helper of the saved passwords, for the tests that start programs.

#![allow(dead_code)]

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::traits::{AskLogin, AskResult, Askpass, Boxed, Stop};
use ksp_base::{Env, Object, exec, js, paths};
use ksp_ssh::askpass::{Answered, AskpassServer, Question, Questions, ServerOptions};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::panic::Location;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

pub const NAME: &str = "WEB1_PASSWORD";
pub const VALUE: &str = "correct horse 42";

/// A folder of one test, removed when it goes out of scope. Its path is short, as a socket stands in it, and has no
/// "ssh" in it.
pub struct Scratch {
    pub path: String,
}

impl Scratch {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("ksp-w{}-{}", tmp_names::tag(), NEXT.fetch_add(1, Ordering::Relaxed));
        // As the tests of the JavaScript: the temporary folder of a Mac is too long for a socket.
        let dir = std::path::Path::new("/tmp").join(name);
        fs::create_dir_all(&dir).expect("a scratch folder");
        let real = fs::canonicalize(&dir).expect("its real path");
        Scratch {
            path: real.to_str().expect("UTF-8").to_owned(),
        }
    }

    pub fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.path)
    }

    pub fn dir(&self, name: &str) -> String {
        fs::create_dir_all(self.at(name)).expect("a folder");
        self.at(name)
    }

    pub fn script(&self, name: &str, text: &str) -> String {
        script(&self.at(name), text);
        self.at(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Another test can start a program while the file is open for writing, and that program holds it open for a moment: the
/// system then refuses to run it. So `/bin/sh` writes it, which this process never has open.
pub fn script(file: &str, text: &str) {
    let mut env = Env::from_process();
    env.insert("TEXT".into(), text.into());
    env.insert("FILE".into(), file.into());
    let mut shell = exec::command("/bin/sh", &env);
    shell.args(["-c", "printf %s \"$TEXT\" > \"$FILE\" && chmod 755 \"$FILE\""]);
    let made = started(&mut shell).wait().expect("a script");
    assert!(made.success());
}

/// Starts a program of a test as the node starts one: alone, so that it holds no pipe of another one.
pub fn started(command: &mut std::process::Command) -> std::process::Child {
    ksp_base::started::spawn_alone(|| command.spawn()).expect("a program")
}

/// `Command::output`, with the start made alone.
pub fn output(command: &mut std::process::Command) -> std::process::Output {
    use std::process::Stdio;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    started(command).wait_with_output().expect("the end")
}

pub fn read(file: &str) -> String {
    fs::read_to_string(file).unwrap_or_else(|e| panic!("{file}: {e}"))
}

pub fn mode(file: &str) -> u32 {
    fs::metadata(file).expect("a file").permissions().mode() & 0o777
}

pub fn names(dir: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("a folder")
        .map(|entry| entry.expect("an entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// What a program gave.
#[derive(Debug, PartialEq, Eq)]
pub struct Gave {
    pub code: Option<i32>,
    pub signal: Option<i32>,
    pub out: String,
}

pub fn gave(code: i32, out: &str) -> Gave {
    Gave {
        code: Some(code),
        signal: None,
        out: out.into(),
    }
}

/// Runs a program; `on_pid` gets its pid at once.
pub async fn run(file: &str, args: &[&str], env: &Env, on_pid: impl FnOnce(u32)) -> Gave {
    let mut command = tokio::process::Command::from(exec::command(file, env));
    command
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let child = ksp_base::started::spawn_alone(|| command.spawn()).unwrap_or_else(|e| panic!("{file}: {e}"));
    on_pid(child.id().expect("a pid"));
    let output = child.wait_with_output().await.expect("the end");
    Gave {
        code: output.status.code(),
        signal: output.status.signal(),
        out: String::from_utf8(output.stdout).expect("UTF-8"),
    }
}

/// The program file of ksproxy as the helper: this test program, whose test `helper_process` is the helper then. A
/// test program writes to its standard output, so the answer goes to another descriptor.
pub fn helper_program(scratch: &Scratch, name: &str) -> String {
    let own = std::env::current_exe().expect("this program");
    let own = own.to_str().expect("UTF-8");
    let text = format!(
        "#!/bin/sh\nexport KSP_TEST_WORDS=\"$#\" KSP_TEST_PID=\"$1\" KSP_TEST_PROMPT=\"$2\"\nexec 3>&1 >/dev/null 2>&1\nexec '{own}' --exact helper_process --nocapture\n"
    );
    scratch.script(name, &text)
}

/// The body of the test `helper_process`: nothing in a run of the tests, the helper when a program file started it.
pub async fn helper_process() {
    let mut env = Env::from_process();
    let words = match env.get("KSP_TEST_WORDS").map(String::as_str) {
        None => return,
        Some("0") => Vec::new(),
        Some(_) => vec![env["KSP_TEST_PID"].clone(), env["KSP_TEST_PROMPT"].clone()],
    };
    exec::at_start();
    let part = ksp_base::self_part::take_part(&mut env);
    assert_eq!(part, Some(ksp_base::self_part::Part::Askpass));
    let code = ksp_ssh::ssh_askpass::main(&words, &env, |text| {
        fs::write("/dev/fd/3", text).expect("the output");
    })
    .await;
    ksp_base::started::exit(code);
}

type Ask = dyn Fn(String, bool, Stop) -> Boxed<'static, Answered> + Send + Sync;

/// Questions that a function answers: the text, whether it is of a jump, and the stop.
pub struct Asked(pub Box<Ask>);

impl Questions for Asked {
    fn ask<'a>(&'a self, question: Question<'a>) -> Boxed<'a, Answered> {
        assert_eq!(question.target, "web1");
        (self.0)(question.text.into(), question.jump, question.stop)
    }
}

pub fn other<F>(ask: impl Fn(String, bool, Stop) -> F + Send + Sync + 'static) -> Option<Arc<dyn Questions>>
where
    F: Future<Output = Answered> + Send + 'static,
{
    Some(Arc::new(Asked(Box::new(move |text, jump, stop| {
        Box::pin(ask(text, jump, stop))
    }))))
}

pub fn always(text: &'static str) -> Option<Arc<dyn Questions>> {
    other(move |_, _, _| async move { Answered::Text(text.into()) })
}

/// The state folder with its socket folder, the session folder, and the helper on them.
pub struct World {
    pub root: Scratch,
    pub env: Env,
    pub session: String,
    pub server: AskpassServer,
}

impl World {
    pub fn new() -> Self {
        Self::with(&[], 5000)
    }

    pub fn with(more: &[(&str, &str)], request_ms: u64) -> Self {
        let root = Scratch::new();
        let own = helper_program(&root, "ksproxy");
        Self::on(root, more, request_ms, &own)
    }

    /// `own` is the program file of ksproxy.
    pub fn on(root: Scratch, more: &[(&str, &str)], request_ms: u64, own: &str) -> Self {
        let mut env = Env::from_process();
        env.insert("KSPROXY_STATE_DIR".into(), root.path.clone());
        env.extend(
            more.iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
        );
        paths::ensure_dir(&paths::socket_dir(&env).expect("a path")).expect("the socket folder");
        let session = root.dir("session");
        let server = AskpassServer::open(ServerOptions {
            request_timeout: Duration::from_millis(request_ms),
            program: Some(own),
            ..ServerOptions::new(&env, &session)
        })
        .expect("the helper");
        World {
            root,
            env,
            session,
            server,
        }
    }

    pub fn login(&self, other: Option<Arc<dyn Questions>>) -> Box<dyn AskLogin> {
        self.server.login("web1", NAME, VALUE, other).expect("a login")
    }
}

pub fn token(login: &dyn AskLogin) -> &str {
    &login.env()["KSPROXY_ASK_TOKEN"]
}

pub fn socket(login: &dyn AskLogin) -> &str {
    &login.env()["KSPROXY_ASK_SOCKET"]
}

pub fn result(login: &dyn AskLogin) -> (bool, bool, Option<String>) {
    let AskResult { asked, given, error } = login.result();
    (asked, given, error)
}

pub fn why(text: &str) -> Option<String> {
    Some(text.into())
}

/// Writes the text to the socket and gives what comes back until the server closes the connection.
pub async fn raw(socket: &str, text: &str) -> String {
    let mut stream = UnixStream::connect(socket).await.expect("the socket");
    // The server can close it before all is written.
    stream.write_all(text.as_bytes()).await.ok();
    let mut got = Vec::new();
    stream.read_to_end(&mut got).await.ok();
    String::from_utf8(got).expect("UTF-8")
}

/// `work.soon().await`: a wait that ends after a minute and names its place, so that no test hangs without a word.
pub trait Soon: Future + Sized {
    #[track_caller]
    fn soon(self) -> impl Future<Output = Self::Output> {
        let place = Location::caller();
        async move {
            let limit = Duration::from_secs(60);
            let ended = tokio::time::timeout(limit, self).await;
            ended.unwrap_or_else(|_| panic!("still waiting after a minute at {place}"))
        }
    }
}

impl<F: Future> Soon for F {}

/// Waits until it holds, at most 10 s.
pub async fn until(what: &str, holds: impl Fn() -> bool) {
    for _ in 0..1000 {
        if holds() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {what}");
}

/// The stand-in of ssh in a folder of its own, with the settings of a test (fake-ssh.sh says what each does).
// macOS takes the variables of its loader, DYLD_*, away from a protected program such as /bin/sh, which the stand-ins
// are, and cargo sets one for every test. So the tests give ssh none, and compare the same on every system.
fn without_dyld(env: &mut Env) {
    env.retain(|name, _| !name.starts_with("DYLD_"));
}

#[test]
fn the_variables_of_the_loader_are_left_out() {
    let mut env: Env = ["DYLD_FALLBACK_LIBRARY_PATH", "DYLD_X", "PATH", "LD_LIBRARY_PATH"]
        .map(|name| (name.to_owned(), "x".to_owned()))
        .into_iter()
        .collect();
    without_dyld(&mut env);
    assert_eq!(env.keys().collect::<Vec<_>>(), ["LD_LIBRARY_PATH", "PATH"]);
}

pub struct Fake {
    pub dir: Scratch,
    pub env: Env,
    pub socket: String,
}

impl Fake {
    pub fn new(settings: &[(&str, &str)]) -> Self {
        let dir = Scratch::new();
        let ssh = dir.script("ssh", include_str!("fake-ssh.sh"));
        let mut env = Env::from_process();
        without_dyld(&mut env);
        env.insert("KSPROXY_SSH".into(), ssh);
        let mut fake = Fake {
            socket: dir.at("ssh-web1"),
            env,
            dir,
        };
        fake.set("LOG", &fake.dir.at("log"));
        for (name, value) in settings {
            fake.set(name, value);
        }
        fake
    }

    pub fn set(&mut self, name: &str, value: &str) {
        if name == "ASK" {
            fs::write(self.dir.at("ask"), value).expect("the questions");
            return;
        }
        self.env.insert(format!("KSPROXY_FAKE_{name}"), value.into());
    }

    /// The words of each ssh that ran, without the helper of the passwords.
    pub fn calls(&self) -> Vec<Vec<String>> {
        let log = fs::read_to_string(self.dir.at("log")).unwrap_or_default();
        let words = |line: &str| {
            line.strip_suffix('|')
                .map(|line| line.split('|').map(str::to_owned).collect())
        };
        log.lines().filter_map(words).collect()
    }

    /// What each ssh was for: `exit`, `-M`, `check`.
    pub fn steps(&self) -> Vec<String> {
        let step = |words: Vec<String>| {
            let op = words.iter().skip_while(|word| *word != "-O").nth(1).cloned();
            op.unwrap_or_else(|| {
                if words.contains(&"-M".to_owned()) {
                    "-M"
                } else {
                    "other"
                }
                .into()
            })
        };
        self.calls().into_iter().map(step).collect()
    }

    pub fn masters(&self) -> Vec<Vec<String>> {
        let all = self.calls().into_iter();
        all.filter(|words| words.contains(&"-M".to_owned())).collect()
    }
}

/// The environment that a stand-in wrote with `env`, without what /bin/sh adds.
pub fn env_of(file: &str) -> Env {
    read(file)
        .lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(name, _)| !["PWD", "OLDPWD", "SHLVL", "_"].contains(name))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

pub fn without_shell(env: &Env) -> Env {
    let mut env = env.clone();
    for name in ["PWD", "OLDPWD", "SHLVL", "_"] {
        env.remove(name);
    }
    env
}

/// The helper as `start` gives it to a kind, with a memory that only writes down what it is told.
pub struct Helper {
    pub server: AskpassServer,
    pub other: Option<Arc<dyn Questions>>,
    pub told: Mutex<Vec<String>>,
}

impl Helper {
    /// The helper beside a stand-in ssh: its settings come after this.
    pub fn new(fake: &mut Fake, other: Option<Arc<dyn Questions>>) -> Self {
        let own = helper_program(&fake.dir, "ksproxy");
        Self::with(fake, other, &own, 5000)
    }

    pub fn with(fake: &mut Fake, other: Option<Arc<dyn Questions>>, own: &str, request_ms: u64) -> Self {
        fake.env.insert("KSPROXY_STATE_DIR".into(), fake.dir.path.clone());
        fake.set("PASSWORD", VALUE);
        fake.set("ASKLOG", &fake.dir.at("asked"));
        paths::ensure_dir(&paths::socket_dir(&fake.env).expect("a path")).expect("the socket folder");
        let server = AskpassServer::open(ServerOptions {
            request_timeout: Duration::from_millis(request_ms),
            program: Some(own),
            ..ServerOptions::new(&fake.env, &fake.dir.dir("session"))
        });
        Helper {
            server: server.expect("the helper"),
            other,
            told: Mutex::default(),
        }
    }

    pub fn told(&self) -> Vec<String> {
        self.told.lock().expect("the memory").clone()
    }

    fn note(&self, what: &str, way: &Object) {
        let name = way.get("name").map(js::to_text).unwrap_or_default();
        self.told.lock().expect("the memory").push(format!("{what} {name}"));
    }
}

impl Askpass for Helper {
    fn login(&self, target: &str, name: &str, value: &str, ask_owner: bool) -> Result<Box<dyn AskLogin>, String> {
        let other = self.other.clone().filter(|_| ask_owner);
        self.server.login(target, name, value, other)
    }

    fn problem(&self, _: &Object, _: bool) -> Option<String> {
        None
    }

    fn worked(&self, way: &Object) {
        self.note("worked", way);
    }

    fn failed(&self, way: &Object) {
        self.note("failed", way);
    }
}

/// The lines of the password questions: whether the answer was right, and the question.
pub fn asked(fake: &Fake) -> Vec<String> {
    let log = fs::read_to_string(fake.dir.at("asked")).unwrap_or_default();
    log.lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(_, rest)| rest.to_owned())
        .collect()
}
