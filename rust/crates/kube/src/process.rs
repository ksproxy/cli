//! A kubectl proxy that runs: it is in the list of programs of ksproxy, it is signalled only while it is not waited
//! for, and dropping it ends it.

use ksp_base::{Env, exec, session, started};
use std::fs::File;
use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

/// How often an exit is looked for.
const LOOK: Duration = Duration::from_millis(20);

struct Held {
    child: Child,
    noted: Option<started::Noted>,
    gone: bool,
}

/// A running program of its own.
pub struct Proxy {
    held: Mutex<Held>,
    pid: i32,
    /// It was started in a session of its own, so its group is signalled.
    group: bool,
}

/// What a proxy is started with.
pub struct Start<'a> {
    pub program: &'a str,
    pub args: &'a [String],
    pub env: &'a Env,
    /// Its standard output and error.
    pub log: File,
    /// In a session of its own, away from the terminal.
    pub group: bool,
    /// The list of programs ends its whole group.
    pub listed_group: bool,
    /// The time of the spawn in milliseconds.
    pub started_at: Option<u64>,
}

#[allow(unsafe_code)]
fn own_session(command: &mut std::process::Command) {
    // SAFETY: between the fork and the exec only setsid runs, which is async-signal-safe and takes nothing.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

impl Proxy {
    /// Starts the program. The error is that of the spawn, or that ksproxy is ending.
    pub fn start(start: Start<'_>) -> io::Result<Arc<Proxy>> {
        let mut command = exec::command(start.program, start.env);
        let log = start.log.try_clone()?;
        command
            .args(start.args)
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(start.log);
        if start.group {
            own_session(&mut command);
        }
        let starting = started::starting().ok_or_else(|| io::Error::other("ksproxy is ending"))?;
        let child = command.spawn()?;
        let noted = starting.noted(
            Some(child.id()),
            &started::Program {
                program: start.program,
                group: start.listed_group,
                started_at: start.started_at,
                socket: None,
            },
        );
        let pid = i32::try_from(child.id()).unwrap_or_default();
        let proxy = Arc::new(Proxy {
            held: Mutex::new(Held {
                child,
                noted: Some(noted),
                gone: false,
            }),
            pid,
            group: start.group,
        });
        watch(Arc::downgrade(&proxy));
        Ok(proxy)
    }

    pub fn pid(&self) -> i32 {
        self.pid
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether it ended; one that did is waited for and taken off the list.
    pub fn exited(&self) -> bool {
        let mut held = self.held();
        if !held.gone && !matches!(held.child.try_wait(), Ok(None)) {
            held.gone = true;
            if let Some(noted) = held.noted.take() {
                noted.forget();
            }
        }
        held.gone
    }

    /// Waits up to `limit` for the exit.
    pub async fn wait(&self, limit: Duration) -> bool {
        let until = tokio::time::Instant::now() + limit;
        while !self.exited() {
            if tokio::time::Instant::now() >= until {
                return false;
            }
            tokio::time::sleep(LOOK).await;
        }
        true
    }

    /// The signal to the program alone.
    pub fn signal(&self, number: i32) {
        let held = self.held();
        // Not waited for: its pid is still its own.
        if !held.gone {
            session::signal(self.pid, number).ok();
        }
    }

    /// The signal to its process group, or to the program alone when it leads none.
    pub fn signal_group(&self, number: i32) {
        let held = self.held();
        if !held.gone && session::signal_group(self.pid, number).is_err() {
            session::signal(self.pid, number).ok();
        }
    }

    /// SIGKILL, to the whole group of one that has a session of its own.
    pub fn kill(&self) {
        if !self.group {
            self.signal(libc::SIGKILL);
            return;
        }
        let sent = {
            let held = self.held();
            !held.gone && session::signal_group(self.pid, libc::SIGKILL).is_ok()
        };
        if sent {
            session::kill_again(&[self.pid]);
        }
    }
}

/// Looks for an exit of its own, so that it is waited for and leaves the list at once.
fn watch(proxy: Weak<Proxy>) {
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.spawn(async move {
            while proxy.upgrade().is_some_and(|proxy| !proxy.exited()) {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        });
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        if self.exited() {
            return;
        }
        self.kill();
        let mut held = self.held();
        // A killed program ends at once; waiting for it leaves no zombie.
        let _ = held.child.wait();
        if let Some(noted) = held.noted.take() {
            noted.forget();
        }
        held.gone = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_proxy_that_is_dropped_ends_with_its_group_and_is_waited_for() {
        let env = Env::from_iter([("PATH".to_owned(), "/usr/bin:/bin".to_owned())]);
        for group in [false, true] {
            let proxy = Proxy::start(Start {
                program: "sleep",
                args: &["60".to_owned()],
                env: &env,
                log: File::create("/dev/null").expect("a log"),
                group,
                listed_group: false,
                started_at: None,
            })
            .expect("sleep");
            let pid = proxy.pid();
            assert!(!proxy.exited() && !session::pid_gone(pid));
            drop(proxy);
            assert!(session::pid_gone(pid), "{group}");
        }
    }

    // test/kube-forward.test.js: a proxy whose group is gone, or that leads none, gets the signal alone.
    #[tokio::test]
    async fn a_signal_to_the_group_of_a_proxy_that_leads_none_reaches_the_proxy() {
        let env = Env::from_iter([("PATH".to_owned(), "/usr/bin:/bin".to_owned())]);
        let proxy = Proxy::start(Start {
            program: "sleep",
            args: &["60".to_owned()],
            env: &env,
            log: File::create("/dev/null").expect("a log"),
            group: false,
            listed_group: false,
            started_at: None,
        })
        .expect("sleep");
        proxy.signal_group(libc::SIGTERM);
        assert!(proxy.wait(Duration::from_secs(20)).await);
    }
}
