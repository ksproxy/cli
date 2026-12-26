//! A stand-in for the client program of a kind, and what `open`, `perform` and the doctor check are given.
//!
//! The stand-in writes each run to a log: its arguments, then its environment. What it answers is in files beside it:
//! `out`, `err` and `code`; `version` for `--version`; and `refuse-options`, which makes it refuse the startup options as
//! a connection pooler does.

#![allow(dead_code)]

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::stand_ins::{StandInFiles, StandInSsh};
use ksp_base::traits::{CallCtx, CheckCtx, OpenCtx, Opened, Say, Stop, Tunnel};
use ksp_base::{Env, Object, js};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::watch;

// One test at a time: a program that is being written must not be open in another thread while one starts.
static ONE: Mutex<()> = Mutex::new(());
static NEXT: AtomicU32 = AtomicU32::new(0);

pub struct Client {
    pub dir: String,
    pub program: String,
    pub env: Env,
    pub said: Arc<Mutex<Vec<String>>>,
    send: watch::Sender<bool>,
    ssh: Arc<StandInSsh>,
    files: Arc<StandInFiles>,
    _one: MutexGuard<'static, ()>,
}

impl Drop for Client {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).ok();
    }
}

impl Client {
    /// A stand-in under the name `name`, which the variable `variable` of the environment gives.
    pub fn new(name: &str, variable: &str) -> Client {
        let one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ksp-sql-{}-{number}", tmp_names::tag()));
        fs::create_dir_all(dir.join("state")).expect("a folder");
        let dir = dir.to_string_lossy().into_owned();
        let program = format!("{dir}/{name}");
        let script = format!(
            r#"#!/bin/sh
d='{dir}'
{{ echo RUN; for a in "$@"; do printf 'ARG %s\n' "$a"; done; env | sed 's/^/ENV /'; }} >> "$d/log"
case "$*" in *--version*) [ -e "$d/sleep-version" ] && {{ echo $$ > "$d/pid"; exec sleep 120; }}; cat "$d/version-err" >&2 2>/dev/null; cat "$d/version" 2>/dev/null; exit "$(cat "$d/version-code" 2>/dev/null || echo 0)";; esac
if [ -e "$d/refuse-options" ] && [ -n "$PGOPTIONS" ]; then echo 'unsupported startup parameter: options' >&2; exit 2; fi
# A run that hangs has said what it says before it does.
[ -e "$d/sleep" ] && {{ cat "$d/err" >&2 2>/dev/null; echo $$ > "$d/pid"; exec sleep 120; }}
# A program left behind that keeps the output open.
[ -e "$d/hold" ] && sleep 4 &
cat > "$d/input"
cat "$d/out" 2>/dev/null
cat "$d/err" >&2 2>/dev/null
exit "$(cat "$d/code" 2>/dev/null || echo 0)"
"#
        );
        fs::write(&program, script).expect("the stand-in");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("a mode");
        let env = Env::from([
            (variable.to_owned(), program.clone()),
            ("KSPROXY_STATE_DIR".to_owned(), format!("{dir}/state")),
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
        ]);
        Client {
            dir,
            program,
            env,
            said: Arc::default(),
            send: watch::channel(false).0,
            ssh: Arc::default(),
            files: Arc::default(),
            _one: one,
        }
    }

    pub fn put(&self, file: &str, text: &str) {
        fs::write(format!("{}/{file}", self.dir), text).expect("a file");
    }

    pub fn remove(&self, file: &str) {
        fs::remove_file(format!("{}/{file}", self.dir)).ok();
    }

    /// The runs since the last look: the arguments of each, and its environment.
    pub fn runs(&self) -> Vec<(Vec<String>, Env)> {
        let log = fs::read_to_string(format!("{}/log", self.dir)).unwrap_or_default();
        self.remove("log");
        let mut runs: Vec<(Vec<String>, Env)> = Vec::new();
        for line in log.lines() {
            if line == "RUN" {
                runs.push((Vec::new(), Env::new()));
            } else if let Some((args, env)) = runs.last_mut() {
                if let Some(arg) = line.strip_prefix("ARG ") {
                    args.push(arg.to_owned());
                } else if let Some((name, value)) = line.strip_prefix("ENV ").and_then(|l| l.split_once('=')) {
                    env.insert(name.to_owned(), value.to_owned());
                }
            }
        }
        runs
    }

    pub fn stop(&self) -> Stop {
        self.send.subscribe()
    }

    pub fn stop_now(&self) {
        self.send.send_replace(true);
    }

    pub fn open_ctx<'a>(&'a self, secrets: &'a Env) -> OpenCtx<'a> {
        let said = self.said.clone();
        let say: Say = Arc::new(move |text, _| said.lock().expect("the lines").push(text.to_owned()));
        OpenCtx {
            env: &self.env,
            session_dir: "/nowhere",
            secret_files: &[],
            secret_files_problem: None,
            prepared: None,
            secrets,
            stop: self.stop(),
            say,
            ssh: self.ssh.clone(),
            files: self.files.clone(),
            tunnel: None,
            login: None,
            on_refused: None,
            askpass: None,
            missing_secrets: None,
            reconnect: false,
            extra_ca_bundle: None,
            verbose: false,
            in_screen: false,
            checking: false,
        }
    }

    pub fn call_ctx<'a>(&'a self, secrets: &'a Env, input: &'a Value, opened: &'a Opened) -> CallCtx<'a> {
        CallCtx {
            env: &self.env,
            secrets,
            time_limit: Duration::from_secs(20),
            max_bytes: 1024,
            stop: self.stop(),
            input,
            opened,
        }
    }

    pub fn check_ctx<'a>(&'a self, secrets: &'a Env, opened: &'a Opened) -> CheckCtx<'a> {
        CheckCtx {
            env: &self.env,
            secrets,
            time_limit: Duration::from_secs(20),
            stop: self.stop(),
            opened,
            extra_ca_bundle: None,
        }
    }
}

/// A tunnel to a loopback listener, as start makes one.
pub struct Listening(pub Option<&'static str>);

impl Tunnel for Listening {
    fn address(&self) -> Option<(String, u16, Option<String>)> {
        Some(("127.0.0.1".to_owned(), 40001, self.0.map(str::to_owned)))
    }
}

/// An inventory target from an entry, as the kind validates it.
pub fn target(kind: &dyn ksp_base::traits::Kind, entry: Value) -> Object {
    let entry = entry.as_object().cloned().unwrap_or_default();
    let reviewers = Object::new();
    let mut seen_ports = std::collections::BTreeSet::new();
    let mut ctx = ksp_base::traits::ValidateCtx {
        reviewers: &reviewers,
        seen_ports: &mut seen_ports,
    };
    kind.validate(&entry, "a \"target\"", &mut ctx)
        .map_err(|e| e.0)
        .expect("a good entry")
}

/// The entry of a database target.
pub fn entry(more: Value) -> Value {
    let mut entry = json!({
        "name": "shop",
        "host": "db1.example.com",
        "database": "shop",
        "user": "agent_ro",
        "passwordEnv": "DB_PASSWORD",
        "allow": ["select ...", "set ..."],
    });
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        if value.is_null() {
            entry.as_object_mut().expect("an entry").shift_remove(&key);
        } else {
            entry[key] = value;
        }
    }
    entry
}

impl Client {
    /// What the last run got on its standard input.
    pub fn input(&self) -> String {
        fs::read_to_string(format!("{}/input", self.dir)).unwrap_or_default()
    }

    /// Waits for the stand-in to say that it sleeps: its pid.
    pub async fn sleeping(&self) -> i32 {
        loop {
            let pid = fs::read_to_string(format!("{}/pid", self.dir)).unwrap_or_default();
            if let Ok(pid) = js::trim(&pid).parse() {
                return pid;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// The working folders of the runs that are left.
    pub fn work_folders(&self) -> usize {
        fs::read_dir(format!("{}/state/run", self.dir)).map_or(0, Iterator::count)
    }
}

/// Whether the process, a child of this one, is gone: waited for here, or already by the runtime.
pub async fn ends(pid: i32) -> bool {
    for _ in 0..2000 {
        let mut status = 0;
        // waitpid only writes the status word that it is given.
        if unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) } != 0 {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    false
}

/// Starts the call, waits until the stand-in runs, and drops the call half way.
pub async fn dropped<T>(client: &Client, call: impl std::future::Future<Output = T>) -> bool {
    client.put("sleep", "");
    let pid = tokio::select! {
        pid = client.sleeping() => pid,
        _ = call => panic!("the call ended"),
    };
    ends(pid).await && client.work_folders() == 0
}

/// Longer than any machine needs to end a run, and far less than the 120 s that a hung stand-in sleeps.
pub const SOON: Duration = Duration::from_secs(60);

/// Sends the stop once the stand-in runs, and gives what the call gave and whether it ended long before the client
/// would have.
pub async fn stopped<T>(client: &Client, call: impl std::future::Future<Output = T>) -> (T, bool) {
    client.put("sleep", "");
    let began = std::time::Instant::now();
    let stop = async {
        client.sleeping().await;
        client.stop_now();
    };
    let (done, ()) = tokio::join!(call, stop);
    (done, began.elapsed() < SOON)
}

impl Client {
    /// From here on the stand-in never ends by itself. Beside itself it writes `start`, and `TERM` when it gets
    /// SIGTERM.
    pub fn endless(&self) {
        let script =
            "#!/bin/sh\ntrap 'echo TERM >> \"$0.log\"; exit 0' TERM\necho start >> \"$0.log\"\nsleep 60 & wait\n";
        fs::write(&self.program, script).expect("the stand-in");
    }

    /// What its runs wrote since the last look.
    pub fn signals(&self) -> String {
        let log = format!("{}.log", self.program);
        let text = fs::read_to_string(&log).unwrap_or_default();
        fs::remove_file(&log).ok();
        text
    }
}
