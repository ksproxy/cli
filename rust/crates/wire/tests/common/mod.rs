//! What the tests of this folder share.

use ksp_base::{Env, exec, js};
use serde_json::Value;
use std::io::Read;
use std::time::Duration;

/// The lines of a packed file of `tests/random/`, which `make.sh` there makes.
#[allow(dead_code)] // each test file takes what it needs
pub fn random_lines(name: &str) -> Vec<Value> {
    lines(&format!("tests/random/{name}.jsonl.gz"))
}

/// The lines of a packed file of this crate.
pub fn lines(file: &str) -> Vec<Value> {
    let file = format!("{}/{file}", env!("CARGO_MANIFEST_DIR"));
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(file).unwrap())
        .read_to_string(&mut text)
        .unwrap();
    text.lines().map(|line| js::parse(line).unwrap()).collect()
}

/// Whether this is the run in UTC; else it makes that run, and fails when that fails.
#[allow(dead_code)]
pub fn in_utc(test: &str) -> bool {
    if std::env::var("KSP_IN_UTC").is_ok() {
        return true;
    }
    let mut env = Env::from_process();
    env.insert("TZ".into(), "UTC".into());
    env.insert("KSP_IN_UTC".into(), "1".into());
    let program = std::env::current_exe().unwrap();
    let args = ["--exact", test, "--nocapture"];
    let ran = exec::run_sync(program.to_str().unwrap(), &args, &env, Duration::from_secs(300));
    let (code, out) = ran.unwrap();
    let out = String::from_utf8_lossy(&out);
    assert!(code == Some(0) && out.contains("1 passed"), "{out}");
    false
}
