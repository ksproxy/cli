//! Folders, stand-in programs and the helper of the saved passwords, for the tests that start programs.

#![allow(dead_code)]

use ksp_base::traits::{AskLogin, AskResult, Boxed, Stop};
use ksp_base::{Env, exec, paths};
use ksp_ssh::askpass::{Answered, AskpassServer, Question, Questions, ServerOptions};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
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
        let name = format!("ksp-w{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(name);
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
    let made = exec::command("/bin/sh", &env)
        .args(["-c", "printf %s \"$TEXT\" > \"$FILE\" && chmod 755 \"$FILE\""])
        .status()
        .expect("a script");
    assert!(made.success());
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
    let child = command.spawn().unwrap_or_else(|e| panic!("{file}: {e}"));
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
