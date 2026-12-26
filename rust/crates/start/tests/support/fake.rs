//! A scratch folder, and the stand-in ssh of the part ssh in it.

#![allow(dead_code)]

use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::PathBuf;

use ksp_base::{Env, paths, started};

/// A folder of one test, removed at its end. Short, so that the paths of its sockets fit.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> Folder {
        // A name of its own, and made only when nothing is there: a folder that a killed run left, of another user too,
        // is never taken over.
        let dir = PathBuf::from(format!("/tmp/kss-{}", paths::random_hex(6).expect("random bytes")));
        fs::DirBuilder::new().mode(0o700).create(&dir).expect("a new folder");
        Folder(dir.canonicalize().expect("its real path"))
    }

    pub fn path(&self) -> &str {
        self.0.to_str().expect("a UTF-8 path")
    }

    pub fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.path())
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.at(name)).unwrap_or_default()
    }

    /// Writes a program of the folder. No program is started while it is open for writing, which would make another
    /// test's start of it fail.
    pub fn script(&self, name: &str, text: &str) -> String {
        let file = self.at(name);
        started::spawn_alone(|| {
            let mut out = fs::File::create(&file).expect("the program");
            out.write_all(text.as_bytes()).expect("written");
            out.set_permissions(fs::Permissions::from_mode(0o755))
                .expect("runnable");
        });
        file
    }

    /// The environment of a ksproxy whose folders are here, with `PATH` as it is.
    pub fn env(&self) -> Env {
        let own = [
            ("HOME", self.path().to_owned()),
            ("PATH", std::env::var("PATH").unwrap_or_default()),
            // The folders of ksproxy itself: HOME of a test moves neither.
            ("KSPROXY_CONFIG_DIR", self.at("c")),
            ("KSPROXY_STATE_DIR", self.at("s")),
            // No keychain of this machine: a Mac has `security` under any HOME.
            ("KSPROXY_SECURITY", "/nonexistent/security".to_owned()),
        ];
        own.into_iter().map(|(name, value)| (name.to_owned(), value)).collect()
    }

    /// The same, with the stand-in of ssh; what each of its calls did is in the file `ssh.log`. See
    /// `crates/ssh/tests/common/fake-ssh.sh` for its settings.
    pub fn env_with_ssh(&self) -> Env {
        let mut env = self.env();
        let ssh = self.script("ssh", include_str!("../../../ssh/tests/common/fake-ssh.sh"));
        env.insert("KSPROXY_SSH".into(), ssh);
        env.insert("KSPROXY_FAKE_LOG".into(), self.at("ssh.log"));
        env
    }

    /// The same, with streams that reach the service at `port` and runs of the client through them; the pid of each
    /// is in the file `pids`.
    pub fn env_with_streams(&self, port: u16, relay: &str) -> Env {
        let mut env = self.env_with_ssh();
        let own = std::env::current_exe().expect("this program");
        let more = [
            ("KSPROXY_FAKE_STREAM", relay.to_owned()),
            ("KSPROXY_FAKE_PROGRAM", own.to_str().expect("UTF-8").to_owned()),
            ("KSPROXY_FAKE_PORT", port.to_string()),
            ("KSPROXY_FAKE_PIDLOG", self.at("pids")),
        ];
        env.extend(more.into_iter().map(|(name, value)| (name.to_owned(), value)));
        env
    }

    /// The pids of the file `pids`.
    pub fn pids(&self) -> Vec<i32> {
        self.read("pids").lines().filter_map(|pid| pid.parse().ok()).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}
