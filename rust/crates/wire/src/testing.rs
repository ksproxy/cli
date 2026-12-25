//! What several tests of this crate share.

use ksp_base::{Env, paths};
use std::fs;
use std::path::Path;

#[path = "../../start/tests/support/room.rs"]
pub mod room;

// Descriptors kept free for each test that runs, under a low limit of open files.
pub const EACH: u64 = 48;

/// A folder of one test, by its real path (`/tmp` is a link on macOS). It is removed when it is dropped.
pub struct Dir(pub String);

impl Dir {
    pub fn new(name: &str) -> Dir {
        // Nearly every test that opens sockets makes its folder first.
        room::take(EACH);
        let root = fs::canonicalize("/tmp").unwrap();
        let dir = format!("{}/kw-{name}-{}", root.display(), paths::random_hex(4).unwrap());
        fs::create_dir(&dir).unwrap();
        Dir(dir)
    }

    pub fn path(&self, name: &str) -> String {
        format!("{}/{name}", self.0)
    }

    /// An environment with its state folder in here.
    pub fn env(&self) -> Env {
        [
            ("KSPROXY_CONFIG_DIR".to_owned(), self.path("cfg")),
            ("KSPROXY_STATE_DIR".to_owned(), self.path("st")),
        ]
        .into_iter()
        .collect()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

pub fn mode_of(path: impl AsRef<Path>) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// The names in a folder, sorted.
pub fn names_in(dir: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Waits until `done` says so; fails after 30 seconds.
pub fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !done() {
        assert!(std::time::Instant::now() < end, "waited too long for {what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
