//! A folder for one test, removed at its end.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

pub struct Temp(String);

impl Temp {
    pub fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "ks-secrets-{}-{}",
            tmp_names::tag(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        );
        // The real path: /tmp is a link on a Mac.
        let base = std::env::temp_dir().canonicalize().expect("a folder for tests");
        let dir = base.join(name);
        std::fs::create_dir(&dir).expect("a new folder");
        Temp(dir.to_str().expect("text").to_owned())
    }

    pub fn path(&self) -> &str {
        &self.0
    }

    pub fn join(&self, name: &str) -> String {
        format!("{}/{name}", self.0)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        std::fs::remove_dir_all(Path::new(&self.0)).ok();
    }
}
