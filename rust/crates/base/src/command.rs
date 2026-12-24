//! src/kinds/engines/command.js: runs one client program for a brokered kind: no shell, an empty private working
//! folder, a small environment with the entries the kind gives, and a stop at the output limit.

use crate::Env;
use crate::js::path;
use crate::{exec, local_folder, paths};
use std::ffi::CString;
use std::fmt;
use std::io;
use std::io::Write;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;
use tokio::sync::watch;

pub const WORK_FOLDER: &str = "run";

/// The folder under the state folder that holds the working folder of each call: mode 0700, never a link or a file.
pub fn work_root(env: &Env) -> io::Result<String> {
    let root = path::join(&[&paths::state_dir(env).map_err(io::Error::other)?, WORK_FOLDER]);
    paths::ensure_dir(&root).map_err(io::Error::other)?;
    if !std::fs::symlink_metadata(&root)?.is_dir() {
        return Err(io::Error::other("the working folder root is not a folder"));
    }
    Ok(root)
}

/// The program as it will run, with an absolute path (`resolveProgram` of src/kinds/command/index.js). A plain name is
/// looked up on the absolute entries of the PATH of ksproxy start. Nothing inside ksproxy's own folders runs.
pub fn resolve_program(program: &str, env: &Env) -> Result<String, String> {
    let found = if path::is_absolute(program) {
        if !is_executable_file(program) {
            return Err(format!("program {program} is not an executable file"));
        }
        program.to_owned()
    } else {
        let dirs = env.get("PATH").map_or("", String::as_str).split(':');
        let mut named = dirs
            .filter(|dir| path::is_absolute(dir))
            .map(|dir| path::join(&[dir, program]));
        let missing = || format!("program {program} was not found on PATH");
        named.find(|file| is_executable_file(file)).ok_or_else(missing)?
    };
    let own = local_folder::own_dirs(env, paths::PLATFORM)?;
    let insensitive = paths::is_case_insensitive(paths::PLATFORM);
    let real = local_folder::realish(&found, paths::PLATFORM);
    let inside = |spelling: &str| {
        own.iter()
            .any(|dir| local_folder::is_inside(spelling, dir, insensitive))
    };
    if inside(&found) || real.is_some_and(|real| inside(&real)) {
        return Err(format!("program {found} is inside ksproxy's own folders"));
    }
    Ok(found)
}

fn is_executable_file(file: &str) -> bool {
    let is_file = std::fs::metadata(file).is_ok_and(|found| found.is_file());
    let Ok(file) = CString::new(file) else {
        return false;
    };
    // SAFETY: `file` is a text that ends in one byte 0 and lives until the call returns.
    is_file && unsafe { libc::access(file.as_ptr(), libc::X_OK) } == 0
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
        if std::fs::remove_dir_all(&self.0).is_err() {
            // The program left a folder that cannot be read or written: the owner takes it back and tries once more.
            open_folders(std::path::Path::new(&self.0));
            std::fs::remove_dir_all(&self.0).ok();
        }
    }
}

// u+rwx on the folder and each folder in it, never through a link.
fn open_folders(folder: &std::path::Path) {
    let Ok(found) = std::fs::symlink_metadata(folder) else {
        return;
    };
    if !found.is_dir() {
        return;
    }
    let mut permissions = found.permissions();
    permissions.set_mode(permissions.mode() | 0o700);
    std::fs::set_permissions(folder, permissions).ok();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        open_folders(&entry.path());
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
    /// The program is killed at the time limit, as `exec::Options::kill_at_limit` says: a call and a doctor check.
    pub kill_at_limit: bool,
    /// Private files of mode 0600, `(name, text)`, written into the working folder before the program starts.
    pub files: &'a [(&'a str, &'a str)],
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

// A new file that only the owner can read and write, whatever the umask.
fn write_private(file: &str, text: &str) -> io::Result<()> {
    let mut made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(file)?;
    made.write_all(text.as_bytes())?;
    made.set_permissions(std::fs::Permissions::from_mode(0o600))
}

/// Runs the program. The working folder is removed in every case; a failure to create it is an error.
pub async fn run_client(client: Client<'_>) -> io::Result<Output> {
    let folder = WorkFolder::new(&work_root(client.env)?)?;
    let cwd = folder.0.as_str();
    for (name, text) in client.files {
        write_private(&path::join(&[cwd, name]), text)?;
    }
    let mut extra = client.child_env.clone();
    for (key, name) in client.folder_paths {
        extra.insert((*key).to_owned(), path::join(&[cwd, name]));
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
            kill_at_limit: client.kill_at_limit,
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
