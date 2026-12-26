//! A `ksproxy start` in this process, as a test of the JavaScript runs `main`: its streams are kept, its signals are sent
//! by the test.

#![allow(dead_code)]

use std::os::fd::AsRawFd;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ksp_base::{Env, js};
use ksp_start::input::Input;
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::start::{Host, StartOptions, start};
use serde_json::Value;

use crate::fake::Folder;
use crate::support::{Kept, kept, pipe};

/// The folders of one test with its inventory, and the environment of the start in it.
pub struct World {
    pub folder: Folder,
    pub env: Env,
    /// Folders of other worlds whose files this one names.
    pub kept: Vec<Folder>,
}

impl World {
    pub fn new(inventory: &Value) -> World {
        let folder = Folder::new();
        let env = folder.env_with_ssh();
        let config = folder.at("c");
        ksp_base::paths::ensure_dir(&config).expect("the folder");
        std::fs::write(format!("{config}/inventory.json"), js::stringify(inventory)).expect("written");
        World {
            folder,
            env,
            kept: Vec::new(),
        }
    }

    /// Keeps the folder of another world as long as this one.
    pub fn keep(&mut self, other: World) {
        self.kept.push(other.folder);
        self.kept.extend(other.kept);
    }

    pub fn state(&self, name: &str) -> String {
        self.folder.at(&format!("s/{name}"))
    }

    pub fn session(&self) -> Option<Value> {
        let text = std::fs::read_to_string(self.state("session/session.json")).ok()?;
        js::parse(&text).ok()
    }

    /// The entries of the audit log, in order.
    pub fn log(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.state("logs/audit.log")).unwrap_or_default();
        text.lines().filter_map(|line| js::parse(line).ok()).collect()
    }
}

/// A start that runs.
pub struct Running {
    pub signals: ProcessSignals,
    pub out: Arc<Kept>,
    pub err: Arc<Kept>,
    done: tokio::task::JoinHandle<Result<i32, String>>,
    _input: std::fs::File,
}

/// Starts `ksproxy start` with the options; `adjust` puts what a test replaces into the host.
pub fn run(env: &Env, options: StartOptions, adjust: impl FnOnce(&mut Host)) -> Running {
    let (read, write) = pipe();
    let (io, out, err) = kept();
    let signals = ProcessSignals::listen().expect("listen");
    let kinds = Arc::new(ksp_kinds::all());
    let mut host = Host::new(kinds, io.clone(), Input::from_fd(read.as_raw_fd()), signals.clone());
    adjust(&mut host);
    let env = env.clone();
    let done = tokio::spawn(async move {
        let code = start(options, env, host).await;
        // The descriptor of the input lives as long as the start.
        drop(read);
        code
    });
    Running {
        signals,
        out,
        err,
        done,
        _input: write,
    }
}

impl Running {
    /// Waits until the text is on stdout or stderr.
    pub async fn said(&self, text: &str) {
        let started = Instant::now();
        while !self.out.text().contains(text) && !self.err.text().contains(text) {
            assert!(
                !self.done.is_finished() && started.elapsed() < Duration::from_secs(60),
                "waited for {text:?}\nstdout: {}\nstderr: {}",
                self.out.text(),
                self.err.text()
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Waits for the last lines, or for the end of a start that has none. True: it is ready.
    pub async fn ready_or_ended(&self) -> bool {
        let started = Instant::now();
        while !self.out.text().contains("Ctrl-C closes every connection.") {
            if self.done.is_finished() {
                return false;
            }
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "neither: {}",
                self.err.text()
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        true
    }

    pub async fn ready(&self) {
        self.said("Ctrl-C closes every connection.").await;
    }

    pub async fn ended(self) -> (Result<i32, String>, String, String) {
        let code = tokio::time::timeout(Duration::from_secs(60), self.done)
            .await
            .expect("it ends")
            .expect("no panic");
        (code, self.out.text(), self.err.text())
    }

    /// Ctrl-C, and the end of the run.
    pub async fn stop(self) -> (Result<i32, String>, String, String) {
        self.signals.send(Signal::Interrupt);
        self.ended().await
    }
}
/// Waits until the control socket takes a connection: the last lines of a start are written by a task of their own, so
/// they can show before the socket is there.
pub async fn control_up(socket: &str) {
    let started = Instant::now();
    while std::os::unix::net::UnixStream::connect(socket).is_err() {
        assert!(started.elapsed() < Duration::from_secs(60), "no control socket");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}
