//! src/web/read.js: what the web page reads of the log files and the session file of a project: the first read, older
//! lines and one record, by a place (device:inode:offset) that stays right when the log is renamed, and the states of the
//! port forwards of a running session. A log is read in pieces, line by line; every file is opened without waiting, so a
//! pipe never blocks, and a file that is no regular file is not read.

use std::collections::{HashSet, VecDeque};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::sync::Arc;

use ksp_base::audit::rotated_logs;
use ksp_base::js::{self, path};
use ksp_base::trust::{MAX_FILE_BYTES, read_limited_file};
use ksp_base::{Env, Object};
use ksp_wire::log_follow::{From, Place, READ_BYTES, each_line};
use ksp_wire::log_read::is_call;
use ksp_wire::token::{TOKEN_FILE_BYTES, token_path, token_state};
use serde_json::Value;

/// The bytes of one record at most: no audit entry comes near it.
const MAX_RECORD_BYTES: u64 = 1024 * 1024;
// The bytes of a session_start entry, looked for before a file is read whole.
const SESSION_START: &[u8] = b"\"session_start\"";

/// What stat says of a file: its device, inode, size and the times of its last change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp(u64, u64, u64, i64, i64, i64, i64);

pub(crate) fn stamp_of(found: &Metadata) -> Stamp {
    Stamp(
        found.dev(),
        found.ino(),
        found.size(),
        found.mtime(),
        found.mtime_nsec(),
        found.ctime(),
        found.ctime_nsec(),
    )
}

/// `mtimeMs`.
pub(crate) fn mtime_ms(found: &Metadata) -> f64 {
    found.mtime() as f64 * 1000.0 + found.mtime_nsec() as f64 / 1e6
}

/// A line of the page as `older_lines` puts it together: a call takes the line of its call_start away.
pub(crate) struct LineItem<T> {
    pub line: T,
    pub call_id: Option<String>,
    pub start: bool,
}

/// The states of the port forwards of a session file, by name, and the stamp of the file that they are of.
pub(crate) struct Forwards {
    stamp: Stamp,
    pub states: Vec<(String, &'static str)>,
}

/// The state and dates of the token of the listener, never its digest.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct TokenDates {
    pub state: &'static str,
    pub created: Option<String>,
    pub expires: Option<String>,
}

// An open regular file, and what stat says of it.
struct Open {
    file: File,
    found: Metadata,
}

impl Open {
    fn place(&self, offset: u64) -> Place {
        Place {
            dev: self.found.dev(),
            ino: self.found.ino(),
            offset,
        }
    }
}

fn open_file(name: &str) -> Option<Open> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(name)
        .ok()?;
    let found = file.metadata().ok().filter(Metadata::is_file)?;
    Some(Open { file, found })
}

// Whether the bytes of a file up to size hold needle, read in pieces that overlap by its length.
fn holds(file: &File, size: u64, needle: &[u8]) -> io::Result<bool> {
    let mut at = 0;
    while at < size {
        let most = (READ_BYTES + needle.len()).min(usize::try_from(size - at).unwrap_or(usize::MAX));
        let mut buffer = vec![0; most];
        let read = file.read_at(&mut buffer, at)?;
        let read = buffer.get(..read).unwrap_or_default();
        if read.windows(needle.len()).any(|piece| piece == needle) {
            return Ok(true);
        }
        at += READ_BYTES as u64;
    }
    Ok(false)
}

// A line that is a JSON object.
fn entry_of(line: &str) -> Option<Object> {
    match js::parse_lossy(line) {
        Ok(Value::Object(entry)) => Some(entry),
        _ => None,
    }
}

// Each entry of the lines of an open file from the byte `from` up to `size`. Gives the byte after the last whole line.
fn read_entries(opened: &Open, from: u64, size: u64, on_entry: &mut impl FnMut(Object, Place)) -> io::Result<u64> {
    each_line(&opened.file, from, size, |line, offset| {
        if let Some(entry) = entry_of(line) {
            on_entry(entry, opened.place(offset));
        }
    })
}

// The log file of a place among the files of the log now, open, with the offset and the older files after it. None when
// the place is no place, no file has its device and inode, or its offset is not where a line begins.
fn open_place(file: &str, at: &str) -> io::Result<Option<(Open, u64, Vec<String>)>> {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let mut parts = at.split(':');
    let (Some(dev), Some(ino), Some(offset), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Ok(None);
    };
    if ![dev, ino, offset].into_iter().all(digits) {
        return Ok(None);
    }
    // An offset that no number holds is past the end of every file.
    let offset: u64 = offset.parse().unwrap_or(u64::MAX);
    let files = log_files(file);
    for (i, name) in files.iter().enumerate() {
        let Some(opened) = open_file(name) else {
            continue;
        };
        let place = opened.place(offset);
        if place.dev.to_string() == dev && place.ino.to_string() == ino && offset <= opened.found.size() {
            let mut before = [0];
            let starts = offset == 0 || (opened.file.read_at(&mut before, offset - 1)? == 1 && before == *b"\n");
            if starts {
                return Ok(Some((opened, offset, files.into_iter().skip(i + 1).collect())));
            }
        }
    }
    Ok(None)
}

// The last `count` items of an open file up to the byte `end`, oldest first. A call takes the line of its call_start
// away, as `ksproxy log` does.
fn last_items<T>(
    opened: &Open,
    end: u64,
    count: usize,
    to_item: &mut impl FnMut(&Object, Place) -> Option<LineItem<T>>,
) -> io::Result<Vec<LineItem<T>>> {
    let mut items: VecDeque<LineItem<T>> = VecDeque::new();
    read_entries(opened, 0, end, &mut |entry, place| {
        let Some(item) = to_item(&entry, place) else {
            return;
        };
        if !item.start && item.call_id.is_some() {
            let start = items.iter().rposition(|one| one.start && one.call_id == item.call_id);
            start.map(|at| items.remove(at));
        }
        items.push_back(item);
        if items.len() > count {
            items.pop_front();
        }
    })?;
    Ok(items.into())
}

// The callIds of the calls in an open file from the byte `from` on that are among `wanted`.
fn ended_after(opened: &Open, from: u64, wanted: &HashSet<String>) -> io::Result<HashSet<String>> {
    let mut ended = HashSet::new();
    read_entries(opened, from, opened.found.size(), &mut |entry, _| {
        let id = entry.get("callId").and_then(Value::as_str);
        if let Some(id) = id.filter(|id| is_call(&entry) && wanted.contains(*id)) {
            ended.insert(id.to_owned());
        }
    })?;
    Ok(ended)
}

pub(crate) fn place_text(place: Place) -> String {
    format!("{}:{}:{}", place.dev, place.ino, place.offset)
}

pub(crate) fn log_files(file: &str) -> Vec<String> {
    let dir = path::dirname(file);
    let rotated = rotated_logs(&dir).into_iter().map(|name| path::join(&[&dir, &name]));
    std::iter::once(file.to_owned()).chain(rotated).collect()
}

pub(crate) fn first_read(file: &str, since: f64, mut on_entry: impl FnMut(Object, Place)) -> io::Result<From> {
    let mut chosen: Vec<(Open, bool)> = Vec::new();
    let mut started = false;
    for (i, name) in log_files(file).iter().enumerate() {
        let Some(opened) = open_file(name) else {
            continue;
        };
        if i > 0 && started && mtime_ms(&opened.found) < since {
            break;
        }
        started = started || holds(&opened.file, opened.found.size(), SESSION_START)?;
        chosen.push((opened, i == 0));
    }
    let mut from = From::Offset(0);
    for (opened, current) in chosen.iter().rev() {
        let end = read_entries(opened, 0, opened.found.size(), &mut on_entry)?;
        if *current {
            from = From::Place(opened.place(end));
        }
    }
    Ok(from)
}

pub(crate) fn older_lines<T>(
    file: &str,
    at: &str,
    count: usize,
    mut to_item: impl FnMut(&Object, Place) -> Option<LineItem<T>>,
) -> io::Result<Option<Vec<T>>> {
    let Some((found, offset, rest)) = open_place(file, at)? else {
        return Ok(None);
    };
    let mut items = last_items(&found, offset, count, &mut to_item)?;
    let wanted = items
        .iter()
        .filter(|item| item.start)
        .filter_map(|item| item.call_id.clone());
    let ended = ended_after(&found, offset, &wanted.collect())?;
    items.retain(|item| !item.start || !item.call_id.as_ref().is_some_and(|id| ended.contains(id)));
    for name in rest {
        if items.len() >= count {
            break;
        }
        let Some(opened) = open_file(&name) else {
            continue;
        };
        let mut older = last_items(&opened, opened.found.size(), count - items.len(), &mut to_item)?;
        older.append(&mut items);
        items = older;
    }
    Ok(Some(items.into_iter().map(|item| item.line).collect()))
}

pub(crate) fn entry_at(file: &str, at: &str) -> io::Result<Option<Object>> {
    let Some((found, offset, _)) = open_place(file, at)? else {
        return Ok(None);
    };
    let most = MAX_RECORD_BYTES.min(found.found.size().saturating_sub(offset));
    let mut bytes = vec![0; usize::try_from(most).unwrap_or_default()];
    let read = found.file.read_at(&mut bytes, offset)?;
    let read = bytes.get(..read).unwrap_or_default();
    let line = read
        .iter()
        .position(|byte| *byte == b'\n')
        .and_then(|end| read.get(..end));
    Ok(line.and_then(|line| entry_of(&String::from_utf8_lossy(line))))
}

pub(crate) fn session_forwards(file: &str, previous: Option<&Arc<Forwards>>) -> Option<Arc<Forwards>> {
    let found = fs::metadata(file).ok().filter(Metadata::is_file)?;
    let stamp = stamp_of(&found);
    if let Some(previous) = previous.filter(|previous| previous.stamp == stamp) {
        return Some(Arc::clone(previous));
    }
    let mut states: Vec<(String, &'static str)> = Vec::new();
    let session = read_limited_file(file, false, MAX_FILE_BYTES).ok();
    let session = session.and_then(|bytes| js::parse_lossy(&String::from_utf8_lossy(&bytes)).ok());
    let list = session.as_ref().and_then(|session| session.get("forwards")?.as_array());
    for forward in list.into_iter().flatten() {
        let Some(name) = forward.get("name").and_then(Value::as_str) else {
            continue;
        };
        // The states that a port forward of a session file can have; any other value is down, as for a target.
        let state = forward.get("state").and_then(Value::as_str);
        let known = ["up", "down", "connecting", "skipped"];
        let state = known.into_iter().find(|known| state == Some(known)).unwrap_or("down");
        match states.iter_mut().find(|(known, _)| known == name) {
            Some(kept) => kept.1 = state,
            None => states.push((name.to_owned(), state)),
        }
    }
    Some(Arc::new(Forwards { stamp, states }))
}

pub(crate) fn token_dates(env: &Env, now: i64) -> TokenDates {
    let unreadable = TokenDates {
        state: "unreadable",
        created: None,
        expires: None,
    };
    // token_state reads token.json whole and waits, so only a regular file of its size is given to it. None there is
    // for token_state to say.
    let found = token_path(env).ok().and_then(|file| fs::metadata(file).ok());
    if found.is_some_and(|found| !found.is_file() || found.size() > TOKEN_FILE_BYTES as u64) {
        return unreadable;
    }
    let state = token_state(env, now);
    TokenDates {
        state: state.word(),
        created: state.record().map(|record| record.created.clone()),
        expires: state.record().map(|record| record.expires.clone()),
    }
}

#[cfg(test)]
#[path = "read_tests.rs"]
mod tests;
