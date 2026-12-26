//! For the unit tests: what a test does to the whole process, as the end of its list, it does in one of its own.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::{Env, exec, started};
use std::fs;
use std::process::Stdio;

/// Runs one test in a process of its own, with a new folder in the variable.
pub(crate) fn run_alone(test: &str, variable: &str) {
    let folder = std::env::temp_dir().join(format!("{variable}-{}", tmp_names::tag()));
    fs::create_dir_all(&folder).unwrap();
    let mut env = Env::from_process();
    env.insert(variable.into(), folder.to_str().unwrap().into());
    let own = std::env::current_exe().unwrap();
    let mut command = exec::command(own.to_str().unwrap(), &env);
    command
        .args(["--exact", test])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = started::spawn_alone(|| command.spawn()).unwrap();
    let ran = child.wait_with_output().unwrap();
    fs::remove_dir_all(&folder).unwrap();
    let out = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success() && out.contains("1 passed"), "{out}");
}
