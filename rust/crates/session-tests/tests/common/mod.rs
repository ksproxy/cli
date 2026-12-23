//! A state folder of a test, and the Node version run on it. Each test needs Node and runs only when asked:
//!   KSPROXY_NODE=/path/to/node cargo test -p ksp-session-tests -- --ignored

// Each test binary uses some of these.
#![allow(dead_code)]

use ksp_base::{Env, exec, js, paths, session};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::time::{Duration, Instant};

/// A folder of one test, with a state and a configuration folder in it. Its path is short, for the sockets, and real,
/// for a Mac.
pub struct World {
    pub root: String,
    pub env: Env,
}

impl World {
    pub fn new() -> World {
        let random = paths::random_bytes(5).expect("random bytes");
        let name: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let root = format!("/tmp/ksn-{name}");
        std::fs::create_dir_all(format!("{root}/cfg")).expect("the folder");
        std::fs::create_dir_all(format!("{root}/home")).expect("the folder");
        let root = std::fs::canonicalize(&root).expect("its real path");
        let root = root.to_str().expect("text").to_owned();
        let env = [
            ("PATH", std::env::var("PATH").expect("PATH")),
            ("HOME", format!("{root}/home")),
            ("KSPROXY_STATE_DIR", format!("{root}/st")),
            ("KSPROXY_CONFIG_DIR", format!("{root}/cfg")),
            // No test reaches a real keychain.
            ("KSPROXY_SECURITY", "/bin/false".to_owned()),
            ("KSPROXY_SECRET_TOOL", "/bin/false".to_owned()),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect();
        World { root, env }
    }

    pub fn inventory(&self, targets: &Value) {
        let text = js::stringify(&serde_json::json!({"targets": targets}));
        let file = format!("{}/cfg/inventory.json", self.root);
        std::fs::write(&file, text).expect("the inventory");
    }

    pub fn session_dir(&self) -> String {
        paths::session_dir(&self.env).expect("the session folder")
    }

    pub fn log_file(&self) -> String {
        paths::audit_log_path(&self.env).expect("the log")
    }

    /// The entries of the log, without what differs from one call to the next.
    pub fn log(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.log_file()).unwrap_or_default();
        text.lines().map(without_time).collect()
    }

    pub fn session(&self) -> Option<Value> {
        session::read_session(&self.session_dir())
    }
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.root).ok();
    }
}

/// A line of the log without its time, its duration and its number.
pub fn without_time(line: &str) -> String {
    let mut entry = js::parse(line).expect("a line of the log");
    let entry = entry.as_object_mut().expect("an entry");
    for key in ["ts", "durationMs", "callId"] {
        if let Some(value) = entry.get_mut(key) {
            *value = Value::Null;
        }
    }
    js::stringify(&Value::Object(entry.clone()))
}

/// A program of Node that runs on the folder of a test. Its drop ends it.
pub struct Node {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Node {
    /// `tests/node/<script>` with `args`.
    pub fn start(world: &World, script: &str, args: &[&str]) -> Node {
        let node = std::env::var("KSPROXY_NODE").expect("KSPROXY_NODE names a Node");
        let file = format!("{}/tests/node/{script}", env!("CARGO_MANIFEST_DIR"));
        let mut command = exec::command(&node, &world.env);
        command
            .arg(file)
            .args(args)
            .current_dir(&world.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        // One at a time with the others: a child holds the pipes of its neighbours until it runs its own file.
        let mut child = ksp_base::started::spawn_alone(|| command.spawn()).expect("Node starts");
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().expect("its output"));
        Node { child, input, output }
    }

    pub fn send(&mut self, message: &Value) {
        self.send_line(&js::stringify(message));
    }

    pub fn send_line(&mut self, line: &str) {
        let input = self.input.as_mut().expect("still open");
        writeln!(input, "{line}").expect("Node reads");
    }

    pub fn line(&mut self) -> String {
        let mut line = String::new();
        self.output.read_line(&mut line).expect("a line of Node");
        assert!(!line.is_empty(), "Node ended");
        js::trim_end(&line).to_owned()
    }

    pub fn close_input(&mut self) {
        self.input = None;
    }

    /// All that it still prints, and its exit code.
    pub fn end(mut self) -> (String, Option<i32>) {
        self.close_input();
        let mut rest = String::new();
        self.output.read_to_string(&mut rest).expect("its output");
        let code = self.child.wait().expect("it ends").code();
        (rest, code)
    }

    /// SIGINT, as Ctrl-C at its terminal.
    pub fn interrupt(&self) {
        let pid = i32::try_from(self.child.id()).expect("a pid");
        session::signal(pid, libc::SIGINT).expect("the signal");
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        // One that was waited for is gone; no other is signalled then.
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

/// Waits for `found` to give something.
pub fn wait_for<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(it) = found() {
            return it;
        }
        assert!(Instant::now() < until, "no {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
