//! src/doctor-folder.js: the temporary state folders of `ksproxy doctor` and `ksproxy portforward`.

use crate::projects::unparsed;
use ksp_base::paths::{ensure_dir, random_bytes, root_state_dir, socket_dir, write_file_atomic};
use ksp_base::session::{is_live, process_start_time};
use ksp_base::traits::Kinds;
use ksp_base::{Env, js};
use serde_json::{Value, json};
use std::fs;
use std::io::{self, ErrorKind};
use std::os::unix::fs::DirBuilderExt;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

/// The prefix of a folder of `ksproxy doctor`.
pub const DOCTOR_FOLDER: &str = "d-";
/// The prefix of a folder of `ksproxy portforward`.
pub const FORWARDS_FOLDER: &str = "f-";
const OWNER: &str = "owner.json";
// A folder without an owner record that has not changed for this long is no live doctor's: a doctor writes its record
// as soon as it has made the folder.
const ABANDONED: Duration = Duration::from_secs(5 * 60);

// The owner record of `pid`: the start time is null when ps cannot tell, and the pid is then trusted.
fn write_owner(folder: &str, pid: i32) -> Result<(), String> {
    let record = json!({"pid": pid, "processStartedAt": process_start_time(pid)});
    let text = format!("{}\n", js::stringify(&record));
    write_file_atomic(&js::path::join(&[folder, OWNER]), text.as_bytes(), || true)?;
    Ok(())
}

// As `mkdtemp`: a new folder of the prefix and six random characters, mode 0700.
fn new_folder(prefix: &str) -> io::Result<String> {
    const SIGNS: &[u8; 62] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    loop {
        let random = random_bytes(6)?;
        let signs = random
            .iter()
            .filter_map(|&byte| SIGNS.get(usize::from(byte) % SIGNS.len()));
        let folder: String = prefix.chars().chain(signs.map(|&sign| char::from(sign))).collect();
        match fs::DirBuilder::new().mode(0o700).create(&folder) {
            Ok(()) => return Ok(folder),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

/// Makes the temporary state folder of one doctor project, or with `FORWARDS_FOLDER` of one project of ksproxy
/// portforward, with the owner record of `pid` (`makeDoctorFolder`).
pub fn make_doctor_folder(env: &Env, pid: i32, prefix: &str) -> Result<String, String> {
    let root = root_state_dir(env)?;
    ensure_dir(&root)?;
    let start = js::path::join(&[&root, prefix]);
    let folder =
        new_folder(&start).map_err(|error| js::system_error(&error, "mkdtemp", &[&format!("{start}XXXXXX")]))?;
    write_owner(&folder, pid)?;
    Ok(folder)
}

// A name that `write_file_atomic` gives the owner record while it writes it.
fn record_temp(name: &str) -> bool {
    name.starts_with("owner.json.") && name.ends_with(".tmp")
}

fn names_of(folder: &str) -> io::Result<Vec<String>> {
    let entries = fs::read_dir(folder)?;
    let mut names = entries
        .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

// `rmSync(path, { recursive: true, force: true })`: a link is removed, never followed.
fn remove(path: &str) -> io::Result<()> {
    let removed = fs::symlink_metadata(path).and_then(|found| {
        if found.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        }
    });
    match removed {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

// Removes what a doctor killed before it wrote its owner record left: a folder without a record, unchanged for long,
// that holds nothing or only temporary files of the record. Any other folder, or a failure, leaves it.
fn remove_abandoned(folder: &str, now: SystemTime) {
    let changed = fs::symlink_metadata(folder).and_then(|found| found.modified());
    let old = changed.is_ok_and(|changed| now.duration_since(changed).is_ok_and(|age| age >= ABANDONED));
    if old && names_of(folder).is_ok_and(|names| names.iter().all(|name| record_temp(name))) {
        remove(folder).ok();
    }
}

// Takes a folder over for `pid`: true once a folder whose owner record names a process that is gone holds the record of
// `pid` instead. A record that is no JSON names no live process; one that is JSON and cannot be read here may name one,
// so its folder is left.
fn take_over(folder: &str, pid: i32, now: SystemTime) -> bool {
    let Ok(bytes) = fs::read(js::path::join(&[folder, OWNER])) else {
        remove_abandoned(folder, now);
        return false;
    };
    let text = String::from_utf8_lossy(&bytes);
    if unparsed(&text, js::parse_lossy) {
        return false;
    }
    let owner = js::parse_lossy(&text).unwrap_or(Value::Null);
    !is_live(&owner) && write_owner(folder, pid).is_ok()
}

// Held while folders are taken over: `ps` runs between the read of a record and the new one, so two runs on threads of
// this process could else both take one folder.
static TAKING: Mutex<()> = Mutex::new(());

// Takes over every folder of `names` whose owner is gone.
fn take_all(root: &str, names: &[String], pid: i32) -> Vec<String> {
    let _one_at_a_time = TAKING.lock().unwrap_or_else(PoisonError::into_inner);
    let now = SystemTime::now();
    let folders = names.iter().map(|name| js::path::join(&[root, name]));
    folders.filter(|folder| take_over(folder, pid, now)).collect()
}

// Removes a folder that was taken over, its owner record last: a folder that cannot be removed keeps the record, and
// the next run takes it over again.
fn remove_folder(folder: &str) {
    let removed = names_of(folder).and_then(|names| {
        for name in names.iter().filter(|name| *name != OWNER) {
            remove(&js::path::join(&[folder, name]))?;
        }
        remove(folder)
    });
    removed.ok();
}

/// Cleans up after every killed doctor and portforward (`reapDoctorFolders`): each folder of the root state folder named
/// d- or f- and something whose owner is not live is taken over for `pid`, then each kind cleans its socket folder, in
/// reverse list order, and the folder is removed. An entry that is not a folder, a link included, is never followed.
/// Every folder is taken over before the first wait, one run at a time, so that another run finds it live and leaves it. `env` is that of
/// the caller, without credentials. Gives the lines of the kinds.
pub async fn reap_doctor_folders(env: &Env, pid: i32, kinds: &Kinds) -> Result<Vec<String>, String> {
    let root = root_state_dir(env)?;
    let Ok(entries) = fs::read_dir(&root) else {
        return Ok(Vec::new());
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.starts_with(DOCTOR_FOLDER) || name.starts_with(FORWARDS_FOLDER))
        .collect();
    names.sort();
    let mut lines = Vec::new();
    for folder in take_all(&root, &names, pid) {
        let moved = env.with_state_folder(&folder);
        let sockets = socket_dir(&moved)?;
        for kind in kinds.0.iter().rev() {
            lines.extend(kind.reap_stale(&sockets, &moved).await);
        }
        remove_folder(&folder);
    }
    Ok(lines)
}

#[cfg(test)]
mod tests;
