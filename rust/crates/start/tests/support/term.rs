//! A start whose streams are terminals, as `tty` of test/start-ids.test.js: what is written is kept, byte for byte.

#![allow(dead_code)]

use std::io::{Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ksp_base::{Env, Object, audit};
use ksp_start::input::Input;
use ksp_start::io::{Io, Stream};
use ksp_start::live::Rows;
use ksp_start::many::{Plan, start_many};
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::start::{Host, StartOptions, start};
use serde_json::Value;

use crate::session::World;
use crate::support::{pipe, terminal};

#[derive(Default)]
pub struct Screen {
    text: Mutex<String>,
    pub tty: bool,
    pub columns: Option<u64>,
    pub height: Option<u64>,
    pub device: Option<u64>,
    /// Every write fails from now on.
    pub closed: AtomicBool,
    now_tty: AtomicBool,
    /// The width after a resize; 0: as it was.
    pub resized: AtomicU64,
    /// Called with each text before it is kept; an error of it is the error of the write.
    on_write: Mutex<Option<OnWrite>>,
}

pub type OnWrite = Box<dyn Fn(&str, &Screen) -> std::io::Result<()> + Send>;

impl Screen {
    pub fn text(&self) -> String {
        self.text.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// It is a terminal of this width, from before the start reads it.
    pub fn tty_now(&self, width: u64) {
        self.now_tty.store(true, Ordering::SeqCst);
        self.resized.store(width, Ordering::SeqCst);
    }

    pub fn on_write(&self, hook: OnWrite) {
        *self.on_write.lock().unwrap_or_else(PoisonError::into_inner) = Some(hook);
    }
}

impl Stream for Screen {
    fn write(&self, text: &str) -> std::io::Result<()> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        if let Some(hook) = &*self.on_write.lock().unwrap_or_else(PoisonError::into_inner) {
            hook(text, self)?;
        }
        self.text.lock().unwrap_or_else(PoisonError::into_inner).push_str(text);
        Ok(())
    }
    fn is_tty(&self) -> bool {
        self.tty || self.now_tty.load(Ordering::SeqCst)
    }
    fn columns(&self) -> Option<u64> {
        match self.resized.load(Ordering::SeqCst) {
            0 => self.columns,
            width => Some(width),
        }
    }
    fn rows(&self) -> Option<u64> {
        self.height
    }
    fn device(&self) -> Option<u64> {
        self.device
    }
}

#[derive(Clone, Copy)]
pub struct Shape {
    pub tty: bool,
    pub columns: u64,
    pub rows: Option<u64>,
    pub out_device: Option<u64>,
    pub err_device: Option<u64>,
    /// Standard error is no terminal, standard output is one.
    pub err_plain: bool,
}

impl Default for Shape {
    fn default() -> Shape {
        Shape {
            tty: true,
            columns: 100,
            rows: Some(24),
            out_device: None,
            err_device: None,
            err_plain: false,
        }
    }
}

pub fn plain() -> Shape {
    Shape {
        tty: false,
        ..Shape::default()
    }
}

pub fn screen(shape: Shape, device: Option<u64>) -> Arc<Screen> {
    Arc::new(Screen {
        tty: shape.tty,
        columns: shape.tty.then_some(shape.columns),
        height: shape.rows.filter(|_| shape.tty),
        device,
        ..Screen::default()
    })
}

/// The environment of the test world: a known TERM, and no colour unless asked.
pub fn env_of(world: &World, extra: &[(&str, &str)]) -> Env {
    let mut env = world.env.clone();
    env.insert("TERM".into(), "xterm".into());
    env.insert("NO_COLOR".into(), "1".into());
    for (name, value) in extra {
        if value.is_empty() {
            env.remove(*name);
        } else {
            env.insert((*name).into(), (*value).into());
        }
    }
    env
}

pub struct Term {
    pub out: Arc<Screen>,
    pub err: Arc<Screen>,
    pub signals: ProcessSignals,
    pub rows: Option<Rows>,
    done: tokio::task::JoinHandle<Result<i32, String>>,
    _input: std::fs::File,
    _quiet: Option<crate::support::Quiet>,
}

/// Starts `ksproxy start`; `adjust` puts what a test replaces into the host. The log is followed every 20 ms.
pub fn launch(env: &Env, options: StartOptions, shape: Shape, adjust: impl FnOnce(&mut Host, &Env)) -> Term {
    let env_of_start = env.clone();
    spawn(env, shape, piped(), adjust, move |host| {
        start(options, env_of_start, host)
    })
}

/// `ksproxy start --project a,b` (or `--all-projects` with `every`).
pub fn launch_many(
    env: &Env,
    projects: &[Option<&str>],
    every: bool,
    options: StartOptions,
    shape: Shape,
    adjust: impl FnOnce(&mut Host, &Env),
) -> Term {
    let plan = Plan {
        projects: projects.iter().map(|p| p.map(str::to_owned)).collect(),
        every_project: every,
        options,
    };
    let env_of_start = env.clone();
    spawn(env, shape, piped(), adjust, move |host| {
        start_many(plan, env_of_start, host)
    })
}

/// The same, with a terminal as standard input, to type into the picker.
pub fn launch_many_typed(
    env: &Env,
    projects: &[Option<&str>],
    options: StartOptions,
    shape: Shape,
    adjust: impl FnOnce(&mut Host, &Env),
) -> Term {
    let plan = Plan {
        projects: projects.iter().map(|p| p.map(str::to_owned)).collect(),
        every_project: false,
        options,
    };
    let env_of_start = env.clone();
    let (screen, side, quiet) = terminal();
    // What is echoed is read, so that the terminal never fills.
    let mut echoed = screen.try_clone().expect("the terminal");
    std::thread::spawn(move || while matches!(echoed.read(&mut [0; 256]), Ok(1..)) {});
    spawn(env, shape, (side, screen, Some(quiet)), adjust, move |host| {
        start_many(plan, env_of_start, host)
    })
}

type Typing = (OwnedFd, std::fs::File, Option<crate::support::Quiet>);

fn piped() -> Typing {
    let (read, write) = pipe();
    (read, write, None)
}

fn spawn<F>(
    env: &Env,
    shape: Shape,
    (read, write, quiet): Typing,
    adjust: impl FnOnce(&mut Host, &Env),
    run: impl FnOnce(Host) -> F,
) -> Term
where
    F: std::future::Future<Output = Result<i32, String>> + Send + 'static,
{
    let of_err = Shape {
        tty: shape.tty && !shape.err_plain,
        ..shape
    };
    let (out, err) = (screen(shape, shape.out_device), screen(of_err, shape.err_device));
    let io = Io {
        stdout: out.clone(),
        stderr: err.clone(),
    };
    let signals = ProcessSignals::listen().expect("listen");
    let kinds = Arc::new(ksp_kinds::all());
    let mut host = Host::new(kinds, io, Input::from_fd(read.as_raw_fd()), signals.clone());
    host.limits.follow = Duration::from_millis(20);
    adjust(&mut host, env);
    let rows = host.rows.clone();
    let run = run(host);
    let done = tokio::spawn(async move {
        let code = run.await;
        drop(read);
        code
    });
    Term {
        out,
        err,
        signals,
        rows,
        done,
        _input: write,
        _quiet: quiet,
    }
}

/// The inventory of a project of a test world.
pub fn project(world: &World, name: &str, inventory: &Value) {
    let folder = world.folder.at("c/projects");
    ksp_base::paths::ensure_dir(&folder).expect("the folder");
    std::fs::write(format!("{folder}/{name}.json"), ksp_base::js::stringify(inventory)).expect("written");
}

impl Term {
    pub async fn until(&self, what: &str, check: impl Fn(&Term) -> bool) {
        let started = Instant::now();
        while !check(self) {
            assert!(
                !self.done.is_finished() && started.elapsed() < Duration::from_secs(60),
                "waited for {what}\nstdout: {:?}\nstderr: {:?}",
                self.out.text(),
                self.err.text()
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    pub fn types(&self, text: &str) {
        (&self._input).write_all(text.as_bytes()).expect("typed");
    }

    /// Ready: the row with this status is there.
    pub async fn begun_or(&self, status: &str) {
        self.until(status, |term| {
            term.out.text().contains(status) || term.out.text().contains("session_start")
        })
        .await;
    }

    pub async fn shows(&self, text: &str) {
        self.until(text, |term| term.out.text().contains(text)).await;
    }

    /// Ready, and the READY row, which is the first row after the table.
    pub async fn begun(&self) {
        self.shows("Leave this running").await;
        self.shows("READY").await;
    }

    pub async fn ended(self) -> (Result<i32, String>, String, String) {
        let code = tokio::time::timeout(Duration::from_secs(60), self.done)
            .await
            .expect("it ends")
            .expect("no panic");
        (code, self.out.text(), self.err.text())
    }

    pub async fn stop(self) -> (Result<i32, String>, String, String) {
        self.signals.send(Signal::Interrupt);
        self.ended().await
    }
}

/// Appends the entries to the audit log, as the sessions of an agent do.
pub fn feed(log: &str, entries: &[Value]) {
    for entry in entries {
        let entry: Object = entry.as_object().cloned().expect("an entry");
        audit::append_audit(log, &entry).expect("appended");
    }
}
