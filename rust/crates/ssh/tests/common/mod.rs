//! What several tests of this crate use.

#![allow(dead_code)]

use ksp_base::{Object, js};
use serde_json::Value;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub fn object(value: &Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

pub fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// The items of a list as `String(item)` gives them; none for what is no list.
pub fn texts(value: &Value) -> Vec<String> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().map(js::to_text).collect()
}

/// The lines of a file of JSON lines, packed or not.
pub fn lines(file: &Path) -> Vec<Value> {
    let bytes = fs::read(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let mut text = String::new();
    if file.extension().is_some_and(|e| e == "gz") {
        flate2::read::GzDecoder::new(bytes.as_slice())
            .read_to_string(&mut text)
            .expect("a packed file");
    } else {
        text = String::from_utf8(bytes).expect("UTF-8");
    }
    text.lines().map(|line| js::parse(line).expect("JSON")).collect()
}

/// The files of a random test: the small one of tests/random/, or those of the folder that KSPROXY_RANDOM names whose
/// names start with `name`.
pub fn random_files(name: &str) -> Vec<PathBuf> {
    match std::env::var_os("KSPROXY_RANDOM") {
        Some(dir) => {
            let mut found: Vec<PathBuf> = fs::read_dir(dir)
                .expect("the folder")
                .map(|entry| entry.expect("a file").path())
                .filter(|path| path.file_name().is_some_and(|n| n.to_string_lossy().starts_with(name)))
                .collect();
            found.sort();
            found
        }
        None => {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/random");
            vec![dir.join(format!("{name}.jsonl.gz"))]
        }
    }
}

/// Fails with the first of the differences.
pub fn none_differ(count: usize, wrong: &[String]) {
    println!("{count} calls");
    assert!(
        wrong.is_empty(),
        "{} of {count} differ; the first:\n{}",
        wrong.len(),
        wrong.iter().take(5).cloned().collect::<Vec<_>>().join("\n")
    );
}
