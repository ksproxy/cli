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
