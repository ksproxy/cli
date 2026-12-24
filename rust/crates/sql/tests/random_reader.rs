//! The part against the Node version on calls made at random (random/*.mjs): the same words, the same connection, or
//! the same refusal. Small files of them stand in random/; KSPROXY_RANDOM_SQL names a folder with larger ones:
//!
//! ```bash
//! node random/reader.mjs seed-1 100000 > /tmp/random/1.jsonl
//! node random/reader.mjs seed-1 100000 cql,tsql,oracle > /tmp/random/2.jsonl
//! KSPROXY_RANDOM_SQL=/tmp/random cargo test --release -p ksp-sql --test random_reader -- --nocapture
//! ```

use std::path::PathBuf;

mod common;

fn files() -> Vec<PathBuf> {
    match std::env::var_os("KSPROXY_RANDOM_SQL") {
        Some(dir) => std::fs::read_dir(dir)
            .expect("the folder")
            .map(|entry| entry.expect("a file").path())
            .collect(),
        None => ["reader", "dialects", "connection"]
            .iter()
            .map(|name| PathBuf::from(format!("{}/tests/random/{name}.jsonl.gz", env!("CARGO_MANIFEST_DIR"))))
            .collect(),
    }
}

#[test]
fn random_texts_are_read_as_node_reads_them() {
    let (mut count, mut read) = (0, 0);
    let mut wrong = Vec::new();
    for file in files() {
        common::replay(&file, &mut count, &mut read, &mut wrong);
    }
    println!("{count} answers compared, {read} statements read");
    assert!(count > 0 && wrong.is_empty(), "{}", wrong.join("\n"));
}
