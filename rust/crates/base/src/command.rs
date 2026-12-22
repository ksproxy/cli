//! src/kinds/engines/command.js: runs one client program for a brokered kind: no shell, an empty private working
//! folder, a small environment with the entries the kind gives, and a stop at the output limit.

use crate::Env;
use crate::{exec, paths};
use std::ffi::CString;
use std::fmt;
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::time::Duration;
use tokio::sync::watch;

pub const WORK_FOLDER: &str = "run";

/// The folder under the state folder that holds the working folder of each call: mode 0700, never a link or a file.
pub fn work_root(env: &Env) -> io::Result<String> {
    let root = crate::js::path::join(&[&paths::state_dir(env).map_err(io::Error::other)?, WORK_FOLDER]);
    paths::ensure_dir(&root).map_err(io::Error::other)?;
    if !std::fs::symlink_metadata(&root)?.is_dir() {
        return Err(io::Error::other("the working folder root is not a folder"));
    }
    Ok(root)
}

/// The working folder of one call, removed when it is dropped, also when the call is given up.
struct WorkFolder(String);

impl WorkFolder {
    fn new(root: &str) -> io::Result<Self> {
        let template = CString::new(format!("{root}/cmd-XXXXXX")).map_err(io::Error::other)?;
        let mut name = template.into_bytes_with_nul();
        // SAFETY: the template is a NUL-terminated string that ends in six X, which mkdtemp writes over.
        if unsafe { libc::mkdtemp(name.as_mut_ptr().cast()) }.is_null() {
            return Err(io::Error::last_os_error());
        }
        name.pop();
        let folder = std::ffi::OsString::from_vec(name);
        Ok(WorkFolder(folder.to_string_lossy().into_owned()))
    }
}

impl Drop for WorkFolder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// What a client program is run with.
pub struct Client<'a> {
    /// An absolute path that the kind resolved.
    pub program: &'a str,
    /// The arguments the kind or the user fixed.
    pub fixed_args: &'a [String],
    /// The arguments from the call, each passed as one argument (a SQL statement is one word).
    pub words: &'a [String],
    /// The environment of `ksproxy start`, of which only PATH, HOME, LANG, LC_ALL and TMPDIR reach the child.
    pub env: &'a Env,
    /// The secrets and plain values the child gets in its environment.
    pub child_env: &'a Env,
    /// Entries of the child's environment whose value is the path of the given file name inside the working folder;
    /// the file is not created.
    pub folder_paths: &'a [(&'a str, &'a str)],
    /// HOME of the child is the working folder, so what a client keeps in its home folder goes away with it.
    pub home_in_work_folder: bool,
    pub timeout: Duration,
    pub max_bytes: usize,
    /// True ends the program.
    pub stop: Option<watch::Receiver<bool>>,
    /// Text the child reads on its standard input (a statement that must not reach a command line); without it standard
    /// input is /dev/null.
    pub input: Option<Vec<u8>>,
}

/// What a call gave.
#[derive(Default, Clone, PartialEq, Eq)]
pub struct Output {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub truncated: bool,
    pub cut_off: bool,
}

/// Runs the program. The working folder is removed in every case; a failure to create it is an error.
pub async fn run_client(client: Client<'_>) -> io::Result<Output> {
    let folder = WorkFolder::new(&work_root(client.env)?)?;
    let cwd = folder.0.as_str();
    let mut extra = client.child_env.clone();
    for (key, name) in client.folder_paths {
        extra.insert((*key).to_owned(), crate::js::path::join(&[cwd, name]));
    }
    if client.home_in_work_folder {
        extra.insert("HOME".into(), cwd.to_owned());
    }
    let env = exec::minimal_env(client.env, &extra, false);
    let args: Vec<&str> = client
        .fixed_args
        .iter()
        .chain(client.words)
        .map(String::as_str)
        .collect();
    let stop = client.stop.clone();
    let ran = exec::run(
        client.program,
        &args,
        exec::Options {
            cwd: Some(cwd),
            timeout: client.timeout,
            max_bytes: client.max_bytes,
            stop: client.stop,
            stop_at_limit: true,
            input: client.input,
            ..exec::Options::new(&env)
        },
    )
    .await;
    if let Some(error) = ran.spawn_error {
        return Ok(Output {
            stderr: format!("could not start the program: {error}"),
            ..Output::default()
        });
    }
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    Ok(Output {
        exit_code: ran.exit_code,
        stdout: text(&ran.stdout),
        stderr: text(&ran.stderr),
        timed_out: ran.timed_out || stop.is_some_and(|stop| *stop.borrow()),
        truncated: ran.truncated,
        cut_off: ran.cut_off,
    })
}

/// What it holds of the other side may be a secret, so no message of a failed assert shows it.
impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Output")
            .field("stdout", &format_args!("*** {} bytes", self.stdout.len()))
            .field("stderr", &format_args!("*** {} bytes", self.stderr.len()))
            .field("exit_code", &self.exit_code)
            .field("timed_out", &self.timed_out)
            .field("truncated", &self.truncated)
            .field("cut_off", &self.cut_off)
            .finish()
    }
}

#[cfg(test)]
mod tests;
