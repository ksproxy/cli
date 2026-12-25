//! What several tests of this crate use.

#![allow(dead_code)]

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use serde_json::Value;

pub fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

pub fn texts(value: &Value) -> Vec<String> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().map(|v| text(v).to_owned()).collect()
}

pub fn flags(value: &Value) -> Vec<bool> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().map(|v| v.as_bool() == Some(true)).collect()
}

/// The lines of a file of random calls; `.gz` is unpacked.
pub fn lines(path: &std::path::Path) -> Vec<String> {
    use std::io::Read;
    let bytes = std::fs::read(path).expect("the calls");
    let mut text = String::new();
    if path.extension().is_some_and(|e| e == "gz") {
        flate2::read::GzDecoder::new(&bytes[..])
            .read_to_string(&mut text)
            .expect("gzip");
    } else {
        text = String::from_utf8(bytes).expect("UTF-8");
    }
    text.lines().map(str::to_owned).collect()
}

/// The file of the repository, or every file of the folder that the variable names.
pub fn random_files(name: &str) -> Vec<std::path::PathBuf> {
    match std::env::var_os("KSPROXY_RANDOM") {
        Some(dir) => std::fs::read_dir(dir)
            .expect("the folder")
            .map(|entry| entry.expect("a file").path())
            .filter(|path| path.file_name().is_some_and(|f| f.to_string_lossy().starts_with(name)))
            .collect(),
        None => vec![std::path::PathBuf::from(format!(
            "{}/tests/random/{name}.jsonl.gz",
            env!("CARGO_MANIFEST_DIR")
        ))],
    }
}

pub fn object(value: &Value) -> ksp_base::Object {
    value.as_object().cloned().unwrap_or_default()
}

pub fn env(value: &Value) -> ksp_base::Env {
    let mut env = ksp_base::Env::new();
    for (name, v) in object(value) {
        env.insert(name, text(&v).to_owned());
    }
    env
}

/// What the answer does not wait for.
pub fn now<T>(future: impl std::future::Future<Output = T>) -> T {
    use std::task::{Context, Poll, Waker};
    match std::pin::pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("the kind waited"),
    }
}

/// Some recorded calls have a block rule that Node gave up after 100 ms, so that it blocked, and that ends in time here
/// without matching (DIFFERENCES.md, `regex(...)` rules).
pub fn node_ran_out_of_time(target: &Value, command: &Value, got: Value) -> Value {
    let slow = ".*.*.*.*.*.*.*.*.*.*.*.*x)";
    let rule = target["block"]
        .as_array()
        .and_then(|rules| rules.iter().map(text).find(|r| r.ends_with(slow)));
    let Some(rule) = rule else { return got };
    // A command of mongodb is a document.
    let written = command
        .as_str()
        .map_or_else(|| ksp_base::js::stringify(command), str::to_owned);
    if written.len() < 30 || got["allowed"] != true {
        return got;
    }
    let at = target["block"]
        .as_array()
        .and_then(|rules| rules.iter().position(|r| text(r) == rule));
    let at = at.unwrap_or_default();
    serde_json::json!({
        "allowed": false,
        "blocked": true,
        "reason": format!(
            "blocked for this target: the rule block[{at}] {rule} took longer than 100 ms on this command, so it counts as matching"
        ),
        "short": "blocked",
    })
}

/// The words of a command, as the reader of the kinds splits it.
pub fn words(command: &Value) -> Vec<&str> {
    text(command)
        .split([' ', '\t'])
        .filter(|word| !word.is_empty())
        .collect()
}

/// A folder of one test, removed when it goes out of scope. `path` is its real path.
pub struct Scratch {
    pub path: String,
}

impl Scratch {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ksp-data-{}-{name}", tmp_names::tag()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let real = std::fs::canonicalize(&dir).expect("its real path");
        Scratch {
            path: real.to_str().expect("UTF-8").to_owned(),
        }
    }

    /// A folder whose path has exactly `length` bytes, where the temporary folder leaves room for that: an answer that
    /// holds places in a text depends on the length of the folder that the text names.
    pub fn sized(n: usize, length: usize) -> Self {
        // In /tmp, as the temporary folder of a Mac is too long for the recorded lengths; and the real folder, whose
        // length is what counts, as /tmp of a Mac is a link to /private/tmp.
        let tmp = std::fs::canonicalize("/tmp").expect("/tmp");
        let mut name = format!("k{}-{n}-", tmp_names::tag());
        let short = length.saturating_sub(tmp.as_os_str().len() + 1 + name.len());
        name.push_str(&"x".repeat(short));
        let dir = tmp.join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let real = std::fs::canonicalize(&dir).expect("its real path");
        Scratch {
            path: real.to_str().expect("UTF-8").to_owned(),
        }
    }

    pub fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.path)
    }

    pub fn dir(&self, name: &str) -> String {
        std::fs::create_dir_all(self.at(name)).expect("a folder");
        self.at(name)
    }

    pub fn file(&self, name: &str, text: &str, mode: u32) -> String {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(self.at(name), text).expect("a file");
        std::fs::set_permissions(self.at(name), std::fs::Permissions::from_mode(mode)).expect("the mode");
        self.at(name)
    }

    pub fn link(&self, to: &str, name: &str) {
        std::os::unix::fs::symlink(to, self.at(name)).expect("a link");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Two recorded rules have more than 250 groups inside each other, which the engine here refuses (DIFFERENCES.md,
/// `regex(...)` rules): such an allow rule matches nothing here. The call must be refused, and the answer of the check
/// is then Node's.
pub fn too_deep_for_the_engine(target: &Value, got: &Value) -> bool {
    let deep = |rule: &Value| text(rule).matches("(?:").count() > 250;
    let rules = target["allow"].as_array();
    rules.is_some_and(|rules| rules.iter().any(deep)) && got["allowed"] == false
}

/// One recorded call has an allow rule that Node gave up after 100 ms, so that it matched nothing, and that ends in time
/// here without matching: the same refusal, and Node's answer says that the rule was too slow.
pub fn node_said_too_slow(target: &Value, command: &Value, mut got: Value) -> Value {
    let rule = "regex((a+)+b)";
    let has_rule = target["allow"]
        .as_array()
        .is_some_and(|rules| rules.iter().any(|r| text(r) == rule));
    if has_rule && text(command) == "a".repeat(28) && got["short"] == "not on allowlist" {
        let reason = format!(
            "{}. The rule {rule} took longer than 100 ms on this command, so it was treated as not matching",
            text(&got["reason"])
        );
        got["reason"] = reason.into();
        got["short"] = "regex rule too slow".into();
    }
    got
}

/// Drops `call` once the program that it runs has written its pid to `pid_file`: a future is dropped half way by a
/// select, an early return or a stop, where a promise of Node always reaches its `finally`. The program must be gone
/// soon after, and the folder of the call with it.
pub async fn drop_half_way(call: impl std::future::Future, pid_file: &str, work: &str) {
    use std::time::Duration;
    let started = async {
        loop {
            if let Ok(pid) = std::fs::read_to_string(pid_file)
                && pid.ends_with('\n')
            {
                return pid.trim_end_matches('\n').to_owned();
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let pid = tokio::select! {
        _ = call => panic!("the call ended by itself"),
        pid = tokio::time::timeout(Duration::from_secs(10), started) => pid.expect("the program started"),
    };
    // Gone, or ended and only not yet collected: waitpid collects such a one. No /proc, which macOS has not.
    let pid: libc::pid_t = pid.parse().expect("a pid");
    let running = || {
        let mut status = 0;
        // SAFETY: waitpid writes only to `status`.
        #[allow(unsafe_code)]
        let found = unsafe { libc::waitpid(pid, &raw mut status, libc::WNOHANG) };
        found == 0
    };
    for _ in 0..200 {
        if !running() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!running(), "the program {pid} still runs");
    let left = std::fs::read_dir(work).map_or(0, Iterator::count);
    assert_eq!(left, 0, "the folder of the call is still there");
}

/// The variable that makes a test binary the helper of `holding_the_output`.
const HOLD: &str = "KSP_DATA_HOLD";

/// Lines of a script that leave a program behind in a session of its own, which keeps the output of the script open for
/// three seconds: macOS has no `setsid` program, so the test binary run again is that program. Its own test
/// `hold_the_output` calls `hold_if_asked`. The script goes on once the helper has its session, so that the end of the
/// script's process group cannot reach it; `marker` is a file that says so.
pub fn holding_the_output(marker: &str) -> String {
    let this = std::env::current_exe().expect("the test binary");
    let this = this.to_str().expect("UTF-8");
    format!(
        "{HOLD}='{marker}' '{this}' hold_the_output --exact 3>&1 >/dev/null 2>&1 &\nwhile [ ! -e '{marker}' ]; do /bin/sleep 0.05; done\n"
    )
}

/// In the helper: a session of its own, then the wait. In a normal run of the tests nothing.
pub fn hold_if_asked() {
    let Ok(marker) = std::env::var(HOLD) else { return };
    // SAFETY: setsid takes nothing and only changes what this helper belongs to.
    #[allow(unsafe_code)]
    unsafe {
        libc::setsid();
    }
    std::fs::write(marker, "").expect("the marker");
    std::thread::sleep(std::time::Duration::from_secs(3));
}

/// A stand-in client that never ends by itself. Beside itself it writes `start`, and `TERM` when it gets SIGTERM.
pub const ENDLESS: &str =
    "#!/bin/sh\ntrap 'echo TERM >> \"$0.log\"; exit 0' TERM\necho start >> \"$0.log\"\nsleep 60 & wait\n";

/// What the runs of the stand-in wrote since the last look.
pub fn signals_of(program: &str) -> String {
    let log = format!("{program}.log");
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    std::fs::remove_file(&log).ok();
    text
}
