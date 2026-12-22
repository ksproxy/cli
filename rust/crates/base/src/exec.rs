//! src/exec.js: run a program with a time limit and an output limit. Only the run that waits is here yet.

use crate::Env;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Runs a program with this environment alone and waits for it, as `spawnSync` of Node with a time limit: its exit
/// code and standard output. The code is None when it was ended by a signal or by the time limit; None alone when it
/// could not start.
pub fn run_sync(program: &str, args: &[&str], env: &Env, timeout: Duration) -> Option<(Option<i32>, Vec<u8>)> {
    let env = env.iter().filter(|(key, _)| !key.contains(['=', '\0']));
    let mut child = Command::new(program)
        .args(args)
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + timeout;
    let (send, receive) = mpsc::channel();
    if let Some(mut stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            while let Ok(size @ 1..) = stdout.read(&mut chunk) {
                if send.send(chunk.get(..size).unwrap_or_default().to_vec()).is_err() {
                    break;
                }
            }
        });
    }
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(1)),
            _ => {
                // It may have ended since; either way it is gone after the wait.
                child.kill().ok();
                child.wait().ok();
                break None;
            }
        }
    };
    let mut out = Vec::new();
    // The output ends with the program, unless a program that it left holds it: then what came is kept.
    while let Ok(chunk) = receive.recv_timeout(Duration::from_millis(100)) {
        out.extend(chunk);
    }
    Some((code, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str, env: &Env, timeout: u64) -> Option<(Option<i32>, Vec<u8>)> {
        run_sync("/bin/sh", &["-c", script], env, Duration::from_millis(timeout))
    }

    #[test]
    fn run_sync_gives_the_code_and_the_output() {
        let env = Env::from([("WORD".into(), "hi".into()), ("=state-folder".into(), "/t".into())]);
        assert_eq!(
            sh("printf %s \"$WORD$HOME\"; echo no >&2; exit 3", &env, 5000),
            Some((Some(3), b"hi".to_vec()))
        );
        assert_eq!(
            run_sync("/nonexistent/program", &[], &env, Duration::from_secs(1)),
            None
        );
        let started = Instant::now();
        assert_eq!(sh("echo a; exec sleep 5", &env, 100), Some((None, b"a\n".to_vec())));
        // A program that is left holding the output does not hold the caller.
        assert_eq!(sh("sleep 5 & echo b", &env, 200), Some((Some(0), b"b\n".to_vec())));
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}
