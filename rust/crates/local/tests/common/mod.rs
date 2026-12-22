//! What several tests of this crate use.

#![allow(dead_code)]

use ksp_base::Object;
use ksp_base::traits::Decided;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::symlink;

/// The result of decideLocal, its keys in the order of the JavaScript.
pub fn decision(decided: Decided) -> Value {
    let mut out: Object = decided.ruled.to_json().as_object().cloned().unwrap_or_default();
    // An allowed call gets its trace after `argv`; a refusal has it before what is added to it.
    let trace = decided.ruled.is_allowed().then(|| out.shift_remove("trace")).flatten();
    if let Some(argv) = decided.argv {
        out.insert("argv".into(), json!(argv));
    }
    if let Some(why) = decided.not_reviewed {
        out.insert("notReviewed".into(), json!(why));
    }
    if let Some(trace) = trace {
        out.insert("trace".into(), trace);
    }
    Value::Object(out)
}

/// A folder of one test, removed when it goes out of scope. `path` is its real path.
pub struct Scratch {
    pub path: String,
}

impl Scratch {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ksp-local-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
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

    pub fn file(&self, name: &str, text: &str) -> String {
        fs::write(self.at(name), text).expect("a file");
        self.at(name)
    }

    pub fn link(&self, to: &str, name: &str) {
        symlink(to, self.at(name)).expect("a link");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
