//! What the tests with the stand-in server share.

#![allow(dead_code)]

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::{Env, js};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// The built stand-in (examples/stand_in.rs), beside the folder of the test programs.
pub fn stand_in_program() -> String {
    let test = std::env::current_exe().expect("this program");
    let target = test.parent().and_then(|deps| deps.parent()).expect("the target folder");
    let program = target.join("examples/stand_in");
    assert!(program.is_file(), "cargo did not build the stand-in");
    program.to_string_lossy().into_owned()
}

/// A new folder that is removed when it is dropped.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> Folder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("ksp-mcp-{}-{}", tmp_names::tag(), NEXT.fetch_add(1, Ordering::SeqCst));
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).expect("a folder");
        Folder(std::fs::canonicalize(path).expect("its real path"))
    }

    pub fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }

    pub fn file(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// A stand-in server with these options, its working folder and what it recorded.
pub struct StandIn {
    pub dir: Folder,
    pub argv: Vec<String>,
}

impl StandIn {
    pub fn new(mut options: Value) -> StandIn {
        let dir = Folder::new();
        options["record"] = dir.file("record.jsonl").into();
        StandIn {
            argv: vec![stand_in_program(), js::stringify(&options)],
            dir,
        }
    }

    /// The whole lines of the record; one that is being written is left out.
    pub fn lines(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.dir.file("record.jsonl")).unwrap_or_default();
        text.split('\n').filter_map(|line| js::parse(line).ok()).collect()
    }

    pub fn got(&self) -> Vec<Value> {
        self.lines()
            .iter()
            .filter_map(|entry| entry.get("got").cloned())
            .collect()
    }

    pub fn methods(&self) -> Vec<String> {
        self.got()
            .iter()
            .filter_map(|m| m["method"].as_str().map(str::to_owned))
            .collect()
    }

    pub fn sent(&self, method: &str) -> Vec<Value> {
        self.got()
            .into_iter()
            .filter(|message| message["method"] == method)
            .collect()
    }

    pub fn event(&self, name: &str) -> Option<Value> {
        self.lines().into_iter().find(|entry| entry["event"] == name)
    }

    pub fn pid(&self) -> Option<i32> {
        self.event("start")?["pid"]
            .as_i64()
            .and_then(|pid| i32::try_from(pid).ok())
    }
}

pub fn env() -> Env {
    [
        ("PATH".to_owned(), std::env::var("PATH").unwrap_or_default()),
        ("LANG".to_owned(), "C".to_owned()),
    ]
    .into_iter()
    .collect()
}

pub fn alive(pid: i32) -> bool {
    ksp_base::session::signal(pid, 0).is_ok() && !zombie(pid)
}

// A killed grandchild can stay as a dead entry until its new parent takes it.
fn zombie(pid: i32) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    stat.rsplit_once(')')
        .is_some_and(|(_, rest)| ksp_base::js::trim_start(rest).starts_with('Z'))
}

/// Waits for what `check` gives, up to a time that a slow machine stays far below.
pub async fn wait_for<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub async fn gone(pid: i32) {
    wait_for("the program to be gone", || (!alive(pid)).then_some(())).await;
}

pub fn text_result(text: &str) -> Value {
    json!([{ "type": "text", "text": text }])
}
