//! A made-up machine for a test: a configuration folder, a state folder and the two streams of the command line.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ksp_base::opening_line::Exclusive;
use ksp_base::stand_ins::StandInTerminal;
use ksp_base::traits::{Boxed, OwnerTerminal, Stop, Turn};
use ksp_base::{Env, js};
use ksp_commands::{Host, run_with};
use ksp_start::io::{Io, Stream};
use serde_json::Value;

/// A terminal that cannot ask: that of every test that does not set one, also where the tests run in a terminal.
pub struct NoTerminal(StandInTerminal);

impl Exclusive for NoTerminal {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        self.0.run(work)
    }
}

impl OwnerTerminal for NoTerminal {
    fn can_ask(&self) -> bool {
        false
    }
    fn exclusive(&self, hidden: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        self.0.exclusive(hidden)
    }
    fn note(&self, text: &str) {
        self.0.note(text);
    }
    fn ctrl_c_cancels<'a>(
        &'a self,
        stop: Option<Stop>,
        before: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        self.0.ctrl_c_cancels(stop, before, work)
    }
    fn stop(&self) {
        self.0.stop();
    }
    fn stopped(&self) -> bool {
        self.0.stopped()
    }
}

pub fn no_terminal() -> Arc<NoTerminal> {
    Arc::new(NoTerminal(StandInTerminal::default()))
}

/// A stream that keeps what is written.
#[derive(Default)]
pub struct Keep {
    pub text: Mutex<String>,
    pub tty: bool,
    pub columns: Option<u64>,
}

impl Stream for Keep {
    fn write(&self, text: &str) -> std::io::Result<()> {
        self.text.lock().unwrap().push_str(text);
        Ok(())
    }
    fn is_tty(&self) -> bool {
        self.tty
    }
    fn columns(&self) -> Option<u64> {
        self.columns
    }
    fn rows(&self) -> Option<u64> {
        None
    }
    fn device(&self) -> Option<u64> {
        None
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Ran {
    pub code: i32,
    pub out: String,
    pub err: String,
}

impl Ran {
    pub fn lines(&self) -> Vec<&str> {
        self.out.trim_end_matches('\n').split('\n').collect()
    }
}

/// The part of the host that a test sets.
#[derive(Default, Clone)]
pub struct Screen {
    pub tty: bool,
    pub columns: Option<u64>,
    /// Standard input is a terminal.
    pub stdin: bool,
}

pub fn kinds() -> Arc<ksp_base::traits::Kinds> {
    Arc::new(ksp_kinds::all())
}

pub fn host(out: Arc<Keep>, err: Arc<Keep>) -> Host {
    let mut host = Host::new(
        kinds(),
        Io {
            stdout: out,
            stderr: err,
        },
    );
    host.terminal = Some(no_terminal());
    host.rule_lookup = |_, _| Arc::new(|_, _, _, _| None);
    host.exec_path = "/opt/ksproxy/ksproxy".to_owned();
    host
}

pub async fn run(args: &[&str], env: &Env) -> Ran {
    run_on(args, env, Screen::default()).await
}

pub async fn run_on(args: &[&str], env: &Env, screen: Screen) -> Ran {
    let out = Arc::new(Keep {
        tty: screen.tty,
        columns: screen.columns,
        ..Keep::default()
    });
    let err = Arc::new(Keep::default());
    let words = args.iter().map(|word| (*word).to_owned()).collect();
    let mut made = host(out.clone(), err.clone());
    made.input_tty = Some(screen.stdin);
    let code = run_with(words, env.clone(), made).await;
    let out = out.text.lock().unwrap().clone();
    let err = err.text.lock().unwrap().clone();
    Ran { code, out, err }
}

pub struct World {
    /// The real path of the folder, under /tmp: the path of a call socket below it can be used also on a Mac.
    pub base: String,
    pub env: Env,
}

/// The version of Node that made the recordings of tests/random. A new recording changes it.
pub const RECORDED: &str = "0.31.0";

static COUNT: AtomicUsize = AtomicUsize::new(0);

impl World {
    pub fn new() -> World {
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        // Short: a socket below it has 83 bytes, also on a Mac, where /tmp is /private/tmp.
        let dir = format!("/tmp/k{}-{count}", tmp_names::tag());
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir(&dir).unwrap();
        let base = std::fs::canonicalize(&dir).unwrap().to_str().unwrap().to_owned();
        let mut env = Env::new();
        env.insert("PATH".into(), std::env::var("PATH").unwrap());
        env.insert("KSPROXY_CONFIG_DIR".into(), format!("{base}/cfg"));
        env.insert("KSPROXY_STATE_DIR".into(), format!("{base}/st"));
        // No keychain of this machine: a Mac has `security` under any HOME.
        env.insert("KSPROXY_SECURITY".into(), "/nonexistent/security".into());
        env.insert(
            "KSPROXY_SSH".into(),
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/fake-ssh.sh").into(),
        );
        World { base, env }
    }

    pub fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.base)
    }

    pub fn put(&self, name: &str, text: impl AsRef<[u8]>) {
        let path = self.at(name);
        std::fs::create_dir_all(Path::new(&path).parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    pub fn dir(&self, name: &str) {
        std::fs::create_dir_all(self.at(name)).unwrap();
    }

    pub fn link(&self, to: &str, name: &str) {
        std::os::unix::fs::symlink(to, self.at(name)).unwrap();
    }

    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.at(name)).unwrap()
    }

    pub fn exists(&self, name: &str) -> bool {
        Path::new(&self.at(name)).exists()
    }

    pub fn mode(&self, name: &str) -> u32 {
        std::fs::metadata(self.at(name)).unwrap().permissions().mode() & 0o777
    }

    pub fn chmod(&self, name: &str, mode: u32) {
        std::fs::set_permissions(self.at(name), std::fs::Permissions::from_mode(mode)).unwrap();
    }

    pub fn inventory(&self, value: Value) {
        self.put("cfg/inventory.json", js::stringify(&value));
    }

    pub fn project(&self, name: &str, value: Value) {
        self.put(&format!("cfg/projects/{name}.json"), js::stringify(&value));
    }

    /// The session file of the default project (or `p/NAME`), of this process, which is live.
    pub fn session(&self, folder: &str, targets: Value) {
        let session = serde_json::json!({
            "version": 1, "pid": std::process::id(), "startedAt": "2026-11-20T00:00:00.000Z", "targets": targets,
        });
        ksp_base::session::write_session(&self.at(folder), &session).unwrap();
    }

    /// The lines of a log file.
    pub fn log(&self, name: &str, entries: &[Value]) {
        let text: String = entries
            .iter()
            .map(|entry| match entry {
                Value::String(raw) => format!("{raw}\n"),
                entry => format!("{}\n", js::stringify(entry)),
            })
            .collect();
        self.put(name, text);
    }

    pub async fn run(&self, args: &[&str]) -> Ran {
        run(args, &self.env).await
    }
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.base).ok();
    }
}

/// Whether the tests run as root, which reads a file of mode 000.
pub fn is_root() -> bool {
    // SAFETY: getuid takes nothing and cannot fail.
    #[allow(unsafe_code)]
    let uid = unsafe { libc::getuid() };
    uid == 0
}

/// The time of the day of a `ts`, as the lines of a log show it.
pub fn clock(ts: &str) -> String {
    ksp_base::audit::clock(Some(&ts.into()))
}
