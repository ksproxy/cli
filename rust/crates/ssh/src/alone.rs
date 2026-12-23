//! For the unit tests: what a test does to the whole process, as the end of its list, it does in one of its own.

use ksp_base::{Env, exec};
use std::fs;

/// Runs one test in a process of its own, with a new folder in the variable.
pub(crate) fn run_alone(test: &str, variable: &str) {
    let folder = std::env::temp_dir().join(format!("{variable}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let mut env = Env::from_process();
    env.insert(variable.into(), folder.to_str().unwrap().into());
    let own = std::env::current_exe().unwrap();
    let ran = exec::command(own.to_str().unwrap(), &env)
        .args(["--exact", test])
        .output()
        .unwrap();
    fs::remove_dir_all(&folder).unwrap();
    let out = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success() && out.contains("1 passed"), "{out}");
}
