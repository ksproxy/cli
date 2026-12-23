//! listen.json, the claim of the one listener of a state folder: it is made before anything listens, so two starts can
//! never both listen.

use ksp_base::{js, paths, session, trust};
use serde_json::{Value, json};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::sync::{Mutex, PoisonError};

/// The claim of this process. Its drop removes the file, while that still names this process.
#[derive(Debug)]
pub(super) struct Claim {
    file: String,
    released: Mutex<bool>,
}

type Rename<'a> = &'a dyn Fn(&str, &str) -> io::Result<()>;

fn read(file: &str) -> Option<Value> {
    let bytes = trust::read_limited_file(file, false, trust::MAX_FILE_BYTES).ok()?;
    let record = js::parse(&String::from_utf8_lossy(&bytes)).ok()?;
    record.is_object().then_some(record)
}

/// The pid of a live listener that the file names: None without a file, for one that cannot be read, a dead pid, and a
/// pid that now belongs to another program.
pub(super) fn live_pid(file: &str) -> Option<i32> {
    let record = read(file)?;
    let part = |key: &str| record.get(key).cloned().unwrap_or_default();
    let process = json!({"pid": part("pid"), "processStartedAt": part("processStartedAt")});
    session::is_live(&process).then(|| session::pid_of(&part("pid")))?
}

// Makes the file, which must not be there, in its folder.
fn create(file: &str, text: &str) -> Result<(), String> {
    paths::ensure_dir(&js::path::dirname(file))?;
    let mut options = OpenOptions::new();
    let made = options.write(true).create_new(true).mode(0o600).open(file);
    let mut made = made.map_err(|error| js::system_error(&error, "open", &[file]))?;
    made.write_all(text.as_bytes())
        .map_err(|error| js::system_error(&error, "write", &[]))
}

fn cannot_write(file: &str, problem: &str) -> String {
    format!("cannot write {file}: {problem}")
}

fn refuse_live(file: &str) -> Result<(), String> {
    live_pid(file).map_or(Ok(()), |pid| Err(listening_text(pid)))
}

fn listening_text(pid: i32) -> String {
    format!("another ksproxy expose is listening (pid {pid})")
}

// Moves the file in the way to listen.json.PID.RANDOM.old, a name of this process alone, then removes it. One that is
// gone was moved by another start first. When what was moved names a live listener, another start made its claim just
// before the rename: that claim is put back, and this start is refused.
fn move_aside(file: &str, rename: Rename<'_>) -> Result<(), String> {
    let random = paths::random_hex(6).map_err(|error| cannot_write(file, &error.to_string()))?;
    let old = format!("{file}.{}.{random}.old", std::process::id());
    match rename(file, &old) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(cannot_write(file, &js::system_error(&error, "rename", &[file, &old])));
        }
        Ok(()) => {}
    }
    if let Err(refused) = refuse_live(&old) {
        std::fs::rename(&old, file).map_err(|error| js::system_error(&error, "rename", &[&old, file]))?;
        return Err(refused);
    }
    // A folder that was in the place of the file stays under its new name.
    std::fs::remove_file(old).ok();
    Ok(())
}

impl Claim {
    /// Claims the file. One that names a live listener refuses; any other file there is moved aside, then the claim is
    /// made again, once. Of two starts that find the same dead file, one claims and the other finds that claim at its
    /// own create, and is refused.
    pub(super) fn new(file: &str, text: &str) -> Result<Claim, String> {
        Claim::with(file, text, &|from, to| std::fs::rename(from, to))
    }

    pub(super) fn with(file: &str, text: &str, rename: Rename<'_>) -> Result<Claim, String> {
        let taken = |made: &Result<(), String>| made.as_ref().is_err_and(|problem| problem.starts_with("EEXIST:"));
        let mut made = create(file, text);
        if taken(&made) {
            refuse_live(file)?;
            move_aside(file, rename)?;
            made = create(file, text);
            if taken(&made) {
                refuse_live(file)?;
            }
        }
        made.map_err(|problem| cannot_write(file, &problem))?;
        Ok(Claim {
            file: file.into(),
            released: Mutex::new(false),
        })
    }

    /// Writes the file again; nothing after the release. A write that fails leaves the listener running: status does
    /// not see the change until a write works.
    pub(super) fn write(&self, text: &str) {
        let released = self.released.lock().unwrap_or_else(PoisonError::into_inner);
        if !*released {
            paths::ensure_dir(&js::path::dirname(&self.file))
                .and_then(|()| paths::write_file_atomic(&self.file, text.as_bytes(), || true))
                .ok();
        }
    }

    /// Removes the file, only while it names this process: a file that another start put there stays.
    pub(super) fn release(&self) {
        let mut released = self.released.lock().unwrap_or_else(PoisonError::into_inner);
        if std::mem::replace(&mut *released, true) {
            return;
        }
        let pid = read(&self.file).and_then(|record| record.get("pid")?.as_f64());
        if pid == Some(f64::from(std::process::id())) {
            std::fs::remove_file(&self.file).ok();
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.release();
    }
}
