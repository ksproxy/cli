//! What several tests of this crate use.

#![allow(dead_code)]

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

/// One recorded call has a block rule that Node gave up after 100 ms, so that it blocked, and that ends in time here
/// without matching (DIFFERENCES.md, `regex(...)` rules).
pub fn node_ran_out_of_time(target: &Value, command: &Value, got: Value) -> Value {
    let rule = "regex(GET .*.*.*.*.*.*.*.*.*.*.*.*x)";
    if target["block"] != serde_json::json!([rule]) || text(command).len() < 100 || got["allowed"] != true {
        return got;
    }
    serde_json::json!({
        "allowed": false,
        "blocked": true,
        "reason": format!(
            "blocked for this target: the rule block[0] {rule} took longer than 100 ms on this command, so it counts as matching"
        ),
        "short": "blocked",
    })
}
