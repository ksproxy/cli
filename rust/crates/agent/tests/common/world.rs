//! A folder of its own for a test, and the files of a session in it.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::path::Path;

pub struct Scratch(pub String);

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        // Not under TMPDIR: that of a Mac is so long that the path of a call socket below it cannot be used.
        let dir = Path::new("/tmp").join(format!("ksp-agent-{}-{name}", tmp_names::tag()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("the folder");
        let real = std::fs::canonicalize(&dir).expect("the folder");
        Scratch(real.to_str().expect("text").to_owned())
    }

    pub fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.0)
    }

    pub fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        let path = self.at(name);
        std::fs::create_dir_all(Path::new(&path).parent().expect("a folder")).expect("the folder");
        std::fs::write(path, text).expect("written");
    }

    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.at(name)).expect("read")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}
