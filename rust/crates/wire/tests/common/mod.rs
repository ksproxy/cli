//! What the tests of this folder share.

use ksp_base::js;
use serde_json::Value;
use std::io::Read;

/// The lines of a packed file of `tests/random/`, which `make.sh` there makes.
pub fn random_lines(name: &str) -> Vec<Value> {
    let file = format!("{}/tests/random/{name}.jsonl.gz", env!("CARGO_MANIFEST_DIR"));
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(file).unwrap())
        .read_to_string(&mut text)
        .unwrap();
    text.lines().map(|line| js::parse(line).unwrap()).collect()
}
