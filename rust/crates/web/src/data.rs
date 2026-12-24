//! src/web/data.js: the data of the web page: what it shows, never text. No function here starts a program: whether a
//! process lives is asked with signal 0, never with ps or ssh, and the control socket of a start is asked without a
//! request that does anything. Every value of a file is untrusted: the views clean each text before it is shown.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::sync::Arc;
use std::time::Duration;

use ksp_base::audit::{PORT_KIND, rotated_logs};
use ksp_base::checks::is_target_name;
use ksp_base::js::{self, path};
use ksp_base::own::{kinds_of_session, raw_kinds};
use ksp_base::projects::project_names;
use ksp_base::session::{SESSION_FILE, pid_alive, pid_of};
use ksp_base::shared::{MAX_JSON_DEPTH, too_deep};
use ksp_base::text::clip;
use ksp_base::time::date_ms;
use ksp_base::traits::{Kind, Kinds};
use ksp_base::trust::{MAX_FILE_BYTES, read_limited_file};
use ksp_base::{Env, Object, paths};
use ksp_inventory::inventory::{Inventory, load_inventory};
use ksp_inventory::raw_inventory::raw_items_of_forms;
use ksp_kube::routes::route_asks;
use ksp_wire::log_read::{Subject, is_call, line_subjects};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

use crate::fields::Item;
use crate::read::{Stamp, mtime_ms, stamp_of};

/// The most targets kept of one session file, and of one inventory file that is not valid.
pub(crate) const MAX_TARGETS: usize = 1000;
const MAX_NAME: usize = 64;
/// How long the control socket may take to answer.
pub(crate) const CONTROL_WAIT: Duration = Duration::from_millis(1000);
/// How often a log is read again by the web page.
pub(crate) const FOLLOW: Duration = Duration::from_millis(500);
/// The most bytes read of one log file at a time: rotation keeps a log at 5 MiB.
pub(crate) const MAX_READ_BYTES: u64 = 8 * 1024 * 1024;

/// The words of a session.
pub(crate) mod words {
    pub const HERE: &str = "running here";
    pub const ELSEWHERE: &str = "running elsewhere";
    pub const NO_REQUESTS: &str = "running, takes no requests";
    pub const CLOSING: &str = "closing";
    pub const OPENING: &str = "opening elsewhere";
    pub const STOPPED: &str = "stopped";
}

/// The label and the base of a target of an own kind; none for a kind of ksproxy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Own {
    pub label: String,
    /// The kind whose fields it has: command.
    pub base: String,
}

fn own_of(kind: &dyn Kind) -> Option<Own> {
    (kind.base_key() != kind.names().key).then(|| Own {
        label: kind.names().label.into(),
        base: kind.base_key().into(),
    })
}

/// A target of a project: a valid one, or an entry of a file that is not valid as it is written.
pub(crate) struct Target {
    pub name: Option<String>,
    pub own: Option<Own>,
    /// Its kind, the validated target or the raw entry, and the portforward entry that it uses.
    pub item: Item,
    /// Whether the target opens through a first server.
    pub tunnel: bool,
    written: Option<Object>,
}

impl Target {
    /// `writtenOf`: the entry of a valid target as the file has it. It is no part of the target, so that nothing that
    /// shows a target whole can show it. Only `json_of` reads it.
    pub(crate) fn written(&self) -> Option<&Object> {
        self.written.as_ref()
    }
}

/// One inventory file.
pub(crate) struct Project {
    pub name: Option<String>,
    pub file: String,
    pub log_file: String,
    stamp: Option<Stamp>,
    pub error: Option<String>,
    pub targets: Vec<Target>,
    inventory: Option<Inventory>,
}

impl Project {
    /// `inventoryOf`: the valid inventory that the project was made of, None for a file that is not valid.
    pub(crate) fn inventory(&self) -> Option<&Inventory> {
        self.inventory.as_ref()
    }
}

pub(crate) struct Projects {
    pub projects: Vec<Arc<Project>>,
    pub problem: Option<String>,
}

// The entries of a file that is JSON but no valid inventory, as they are: the objects of the lists of each kind, at the
// top level and under "targets", at most MAX_TARGETS. None when the file cannot be read or is not JSON.
fn raw_targets(kinds: &Kinds, file: &str) -> Vec<Target> {
    let Some(raw) = read_json(file) else {
        return Vec::new();
    };
    let mut targets = Vec::new();
    for kind in raw_kinds(kinds, &raw).iter() {
        let key = kind.names().key;
        let items = raw_items_of_forms(&raw, key).into_iter().take(MAX_TARGETS);
        for entry in items.filter_map(Value::as_object) {
            targets.push(Target {
                name: entry
                    .get("name")
                    .and_then(Value::as_str)
                    .map(|name| clip(name, MAX_NAME)),
                own: own_of(kind),
                item: Item {
                    kind: key.into(),
                    base: own_of(kind).map(|own| own.base),
                    target: None,
                    raw: Some(entry.clone()),
                    forward: None,
                },
                tunnel: false,
                written: None,
            });
        }
    }
    targets.truncate(MAX_TARGETS);
    targets
}

fn read_json(file: &str) -> Option<Value> {
    let bytes = read_limited_file(file, false, MAX_FILE_BYTES).ok()?;
    js::parse_lossy(&String::from_utf8_lossy(&bytes)).ok()
}

// One project: `previous`, that of the same name of the last result, when the stamp of its file is the same.
fn read_project(kinds: &Kinds, env: &Env, name: Option<&str>, previous: Option<&Arc<Project>>) -> Arc<Project> {
    let own = paths::with_project(env, name);
    // Only the name of a project breaks these paths, and the names are those that passed the rule.
    let file = paths::inventory_path(&own).unwrap_or_default();
    let stamp = fs::metadata(&file).ok().map(|found| stamp_of(&found));
    if let Some(previous) = previous.filter(|previous| stamp.is_some() && previous.stamp == stamp) {
        return Arc::clone(previous);
    }
    let mut project = Project {
        name: name.map(str::to_owned),
        log_file: paths::audit_log_path(&own).unwrap_or_default(),
        file,
        stamp,
        error: None,
        targets: Vec::new(),
        inventory: None,
    };
    let hint = paths::init_command(&own).unwrap_or_default();
    let inventory = match load_inventory(&project.file, &hint, kinds) {
        Ok(inventory) => inventory,
        Err(error) => {
            project.error = Some(error.0);
            project.targets = raw_targets(kinds, &project.file);
            return Arc::new(project);
        }
    };
    // The file is read once more for the entries as they are written; an entry that is not found there, as when the
    // file changed in between, is none, and the page falls back to the validated target.
    let mut entries: HashMap<(String, Option<String>), Object> = raw_targets(kinds, &project.file)
        .into_iter()
        .filter_map(|one| Some(((one.item.kind, one.name), one.item.raw?)))
        .collect();
    for kind in inventory.kinds(kinds).iter() {
        let key = kind.names().key;
        let list = inventory.targets().get(key).and_then(Value::as_array);
        for target in list.into_iter().flatten().filter_map(Value::as_object) {
            let name = target.get("name").and_then(Value::as_str).unwrap_or_default();
            project.targets.push(Target {
                name: Some(name.to_owned()),
                own: own_of(kind),
                item: Item {
                    kind: key.into(),
                    base: own_of(kind).map(|own| own.base),
                    target: Some(target.clone()),
                    raw: None,
                    forward: inventory.forward_of_target(key, name).map(str::to_owned),
                },
                tunnel: inventory.route(key, name).is_some_and(route_asks),
                written: entries.remove(&(key.to_owned(), Some(name.to_owned()))),
            });
        }
    }
    project.inventory = Some(inventory);
    Arc::new(project)
}

/// `readProjects`: one project for inventory.json when it exists, then one for each projects/NAME.json, in name order.
/// With `last`, a file whose stamp did not change keeps its project, and when nothing changed `last` itself is given.
pub(crate) fn read_projects(kinds: &Kinds, env: &Env, last: Option<&Arc<Projects>>) -> Arc<Projects> {
    let (names, problem) = project_names(env);
    let before = |name: &Option<String>| last?.projects.iter().find(|project| project.name == *name);
    let projects: Vec<Arc<Project>> = names
        .iter()
        .map(|name| read_project(kinds, env, name.as_deref(), before(name)))
        .collect();
    let same = last.filter(|last| {
        last.problem == problem
            && last.projects.len() == projects.len()
            && projects.iter().zip(&last.projects).all(|(a, b)| Arc::ptr_eq(a, b))
    });
    match same {
        Some(last) => Arc::clone(last),
        None => Arc::new(Projects { projects, problem }),
    }
}

/// What the log says since its last session_start.
#[derive(Clone, Default)]
pub(crate) struct Tally {
    marker: Option<String>,
    // None where the JavaScript has null; a session_start without a pid gives a value that is no pid.
    pid: Option<Value>,
    calls: u64,
    last_call: Option<String>,
    targets: HashMap<String, Lines>,
    attempt: HashMap<String, &'static str>,
}

// The lines of a target: the state of its last line; the time of its last target_reconnect, None within when it has
// none that can be read; and the state of its last line after that reconnect.
#[derive(Clone, Copy)]
struct Lines {
    last: &'static str,
    reconnect_at: Option<Option<i64>>,
    after: Option<&'static str>,
}

/// The state a line of a target gives it.
pub(crate) fn line_state(event: &str) -> Option<&'static str> {
    Some(match event {
        "target_down" => "down",
        "target_recovered" | "target_up" => "up",
        "target_skipped" => "skipped",
        "target_reconnect" => "connecting",
        _ => return None,
    })
}

// The events that tell how a start goes: OPENING, READY, CLOSING and CLOSED.
const MARKERS: [&str; 4] = ["target_opening", "session_start", "session_closing", "session_end"];

// The time of an entry in ms: its ts when that is a text of a time.
fn time_of(entry: &Object) -> Option<i64> {
    date_ms(entry.get("ts").filter(|ts| ts.is_string())?)
}

// The targets of a start that opens: opening from its OPENING line, then skipped after its SKIPPED line, or opened after
// any other line about it. A start opens its targets one after the other, each once, and writes the end of one before
// the OPENING of the next. So an OPENING begins a new attempt, the start of another process, when it comes after READY,
// CLOSING, CLOSED or none, for a target that the attempt has already, or while a target of the attempt has no end, as
// one of a start that was killed. Such an OPENING also clears pid, unless it is the OPENING of a reconnect.
fn attempt_line(tally: &mut Tally, event: Option<&str>, key: &str) {
    if event != Some("target_opening") {
        if let Some(state) = tally.attempt.get_mut(key) {
            *state = if event == Some("target_skipped") {
                "skipped"
            } else {
                "opened"
            };
        }
        return;
    }
    let fresh = tally.marker.as_deref() != Some("target_opening")
        || tally.attempt.contains_key(key)
        || tally.attempt.values().any(|state| *state == "opening");
    if fresh {
        tally.attempt.clear();
        if tally.targets.get(key).is_none_or(|lines| lines.last != "connecting") {
            tally.pid = None;
        }
    }
    tally.attempt.insert(key.to_owned(), "opening");
}

// Whether the start of the last OPENING lines ended without READY: every target it opened was SKIPPED.
fn attempt_ended(tally: &Tally) -> bool {
    !tally.attempt.is_empty() && tally.attempt.values().all(|state| *state == "skipped")
}

// Whether a start whose targets were all SKIPPED so far may still open a target with a tunnel: before the first of them
// it connects to the first servers of the tunnels, which can wait long and writes no line. So when no target of the
// attempt has a tunnel and the inventory file has one, or is not valid and may have had one when the start read it. Not
// once the attempt has a port of the owner: those open after every target.
fn may_tunnel_later(kinds: &Kinds, tally: &Tally, project: &Project) -> bool {
    let ports = format!("{PORT_KIND}:");
    if tally.attempt.keys().any(|key| key.starts_with(&ports)) {
        return false;
    }
    let tunnelled: Vec<String> = project
        .targets
        .iter()
        .filter(|target| target.tunnel)
        .filter_map(|target| {
            let label = match &target.own {
                Some(own) => own.label.as_str(),
                None => kinds.by_key(&target.item.kind)?.names().label,
            };
            Some(format!("{label}:{}", target.name.as_deref()?))
        })
        .collect();
    if project.error.is_none() && tunnelled.is_empty() {
        return false;
    }
    !tunnelled.iter().any(|key| tally.attempt.contains_key(key))
}

/// `feedLogTally`: one entry of the log into the tally; a session_start begins it again.
pub(crate) fn feed(tally: &mut Tally, entry: &Object) {
    let text = |key: &str| entry.get(key).and_then(Value::as_str);
    let event = text("event");
    if event == Some("session_start") {
        let pid = match entry.get("pid") {
            Some(Value::Null) => None,
            Some(pid) => Some(pid.clone()),
            None => Some(Value::Bool(false)),
        };
        *tally = Tally {
            pid,
            ..Tally::default()
        };
    }
    let about = text("kind")
        .zip(text("target"))
        .map(|(kind, target)| format!("{kind}:{target}"));
    if let Some(key) = &about {
        attempt_line(tally, event, key);
    }
    if event.is_some_and(|event| MARKERS.contains(&event)) {
        tally.marker = event.map(str::to_owned);
    }
    if event == Some("session_end") {
        tally.pid = None;
    }
    if is_call(entry) {
        tally.calls += 1;
        tally.last_call = text("ts").map(|ts| clip(ts, MAX_NAME));
    }
    let (Some(state), Some(key)) = (event.and_then(line_state), about) else {
        return;
    };
    let reconnect = event == Some("target_reconnect");
    let reconnect_at = if reconnect {
        Some(time_of(entry))
    } else {
        tally.targets.get(&key).and_then(|lines| lines.reconnect_at)
    };
    let after = (!reconnect && reconnect_at.is_some()).then_some(state);
    let lines = Lines {
        last: state,
        reconnect_at,
        after,
    };
    tally.targets.insert(key, lines);
}

// The entries of the lines of a file that end in a newline, from a byte on: the file, its size, the byte after the last
// whole line, and whether bytes after `from` were left out.
struct LogLines {
    id: (u64, u64),
    size: u64,
    end: u64,
    cut: bool,
    entries: Vec<Object>,
}

// At most the last MAX_READ_BYTES are read, and the line that the cut falls in is left out too. None when the file cannot
// be opened, is no regular file or cannot be read; it is opened without waiting, so a pipe never blocks.
fn read_lines(file: &str, from: u64) -> Option<LogLines> {
    let mut open = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(file)
        .ok()?;
    let found = open.metadata().ok().filter(fs::Metadata::is_file)?;
    let size = found.size();
    let start = from.max(size.saturating_sub(MAX_READ_BYTES));
    open.seek(SeekFrom::Start(start)).ok()?;
    let mut read = Vec::new();
    open.take(size.saturating_sub(start)).read_to_end(&mut read).ok()?;
    let cut = start > from;
    let newline = |byte: &u8| *byte == b'\n';
    let first = if cut {
        read.iter().position(newline).map_or(0, |at| at + 1)
    } else {
        0
    };
    let whole = read.iter().rposition(newline).map_or(0, |at| at + 1);
    let text = String::from_utf8_lossy(read.get(first..whole).unwrap_or_default());
    let entries = text.split('\n').filter_map(|line| match js::parse_lossy(line) {
        Ok(Value::Object(entry)) => Some(entry),
        _ => None,
    });
    Some(LogLines {
        id: (found.dev(), found.ino()),
        size,
        end: start + whole as u64,
        cut,
        entries: entries.collect(),
    })
}

// The entries of the current log file, then those of each older file, newest first, put before them while `enough`
// says no for the entries so far. A file that was cut ends it, as the lines before it are not all there; an older file
// that is the current one under its new name is not read twice.
fn read_back(file: &str, enough: impl Fn(&[Object]) -> bool) -> (Option<LogLines>, Vec<Object>) {
    let mut current = read_lines(file, 0);
    let mut entries = current
        .as_mut()
        .map(|lines| std::mem::take(&mut lines.entries))
        .unwrap_or_default();
    let mut cut = current.as_ref().is_some_and(|lines| lines.cut);
    let dir = path::dirname(file);
    for name in rotated_logs(&dir) {
        if cut || enough(&entries) {
            break;
        }
        let Some(older) = read_lines(&path::join(&[&dir, &name]), 0) else {
            continue;
        };
        if current.as_ref().is_some_and(|current| current.id == older.id) {
            continue;
        }
        let mut before = older.entries;
        before.append(&mut entries);
        entries = before;
        cut = older.cut;
    }
    (current, entries)
}

// What was read of a log: the current file and the byte after its last whole line, None without one, and the tally.
struct LogState {
    id: Option<(u64, u64)>,
    offset: u64,
    tally: Tally,
}

// The whole log again, back to the file that holds the last session_start, or all of it when none does.
fn full_scan(file: &str) -> Arc<LogState> {
    let started = |entry: &Object| entry.get("event").is_some_and(|event| event == "session_start");
    let (current, entries) = read_back(file, |read| read.iter().any(started));
    let mut tally = Tally::default();
    for entry in &entries {
        feed(&mut tally, entry);
    }
    Arc::new(LogState {
        id: current.as_ref().map(|current| current.id),
        offset: current.as_ref().map_or(0, |current| current.end),
        tally,
    })
}

// The tally of the log: what the last view read goes on with the lines that came after it while the current file is the
// same one and did not get shorter; with no file then and none now, it stays. Anything else is read whole again.
fn scan_log(file: &str, previous: Option<&Arc<LogState>>) -> Arc<LogState> {
    let Some(previous) = previous else {
        return full_scan(file);
    };
    let Some(more) = read_lines(file, previous.offset) else {
        return match previous.id {
            None => Arc::clone(previous),
            Some(_) => full_scan(file),
        };
    };
    if previous.id != Some(more.id) || more.size < previous.offset {
        return full_scan(file);
    }
    let mut tally = previous.tally.clone();
    for entry in &more.entries {
        feed(&mut tally, entry);
    }
    Arc::new(LogState {
        id: previous.id,
        offset: more.end,
        tally,
    })
}

// The allow and block rules of a target or a record, as one text: a missing or empty block list is none. Rules more than
// MAX_JSON_DEPTH levels deep, which no valid file has, are never the same as those of a valid file.
fn rules_of(target: &Value) -> String {
    let block = target
        .get("block")
        .filter(|block| block.as_array().is_some_and(|list| !list.is_empty()));
    let rules = Value::Array(vec![
        target.get("allow").cloned().unwrap_or_default(),
        block.cloned().unwrap_or_default(),
    ]);
    if too_deep(&rules, MAX_JSON_DEPTH) {
        "too deep".into()
    } else {
        js::stringify(&rules)
    }
}

// What the session file says of one target.
struct Subjected {
    // The label of its kind and its name, as the lines of the log name it.
    key: String,
    kind: String,
    own: Option<Own>,
    name: String,
    state: &'static str,
    // None for a selected target without a record, which is skipped and runs no rules.
    rules: Option<String>,
}

// A record that can be shown: an object of a known kind with a name that passes the rule of target names.
fn good_record(kinds: &Kinds, record: &Value) -> bool {
    let text = |key: &str| record.get(key).and_then(Value::as_str);
    record.is_object()
        && text("kind").is_some_and(|kind| kinds.by_key(kind).is_some())
        && text("name").is_some_and(is_target_name)
}

fn subject_of(kinds: &Kinds, subject: &Subject) -> Option<Subjected> {
    let (kind, name, state, rules) = match subject {
        Subject::Skipped(selected) => (selected.kind, selected.name, "skipped", None),
        Subject::Target(record) => {
            let text = |key: &str| record.get(key).and_then(Value::as_str);
            // Any value but up and connecting is down, such as auth or fail of a cluster.
            let state = match text("state") {
                Some("up") => "up",
                Some("connecting") => "connecting",
                _ => "down",
            };
            (text("kind")?, text("name")?, state, Some(rules_of(record)))
        }
    };
    let found = kinds.by_key(kind)?;
    Some(Subjected {
        key: format!("{}:{name}", found.names().label),
        kind: kind.into(),
        own: own_of(found),
        name: name.into(),
        state,
        rules,
    })
}

// What line_subjects is given of a session file: its selection, its own kinds and the records that can be shown.
fn listed(session: &Value, records: Vec<Value>) -> Object {
    let mut good = Object::new();
    if let Some(selected) = session.get("selected") {
        good.insert("selected".into(), selected.clone());
    }
    if let Some(kinds) = session.get("kinds") {
        good.insert("kinds".into(), kinds.clone());
    }
    good.insert("targets".into(), records.into());
    good
}

// The targets of a session file in the order of status, given only the records that can be shown: at most MAX_TARGETS,
// and the number of the others.
fn subjects_of(kinds: &Kinds, session: &Value) -> (Vec<Subjected>, usize) {
    let kinds = &kinds_of_session(kinds, session);
    let records = session.get("targets").and_then(Value::as_array).into_iter().flatten();
    let records: Vec<Value> = records.filter(|record| good_record(kinds, record)).cloned().collect();
    let good = listed(session, records);
    // It is None only for a record without a kind and a name, and each has both.
    let all = line_subjects(kinds, &good).unwrap_or_default();
    let list = all
        .iter()
        .take(MAX_TARGETS)
        .filter_map(|one| subject_of(kinds, one))
        .collect();
    (list, all.len().saturating_sub(MAX_TARGETS))
}

// The session file as read.
struct SessionFile {
    stamp: Stamp,
    mtime_ms: f64,
    pid: Option<i32>,
    started_at: Option<String>,
    subjects: Vec<Subjected>,
    more: usize,
}

// The session file, read again only when its stamp changed. None when it is missing, no regular file, larger than 4 MiB,
// not JSON or not an object.
fn session_file(kinds: &Kinds, own: &Env, previous: Option<&Arc<SessionFile>>) -> Option<Arc<SessionFile>> {
    let file = path::join(&[&paths::session_dir(own).ok()?, SESSION_FILE]);
    let found = fs::metadata(&file).ok().filter(fs::Metadata::is_file)?;
    let stamp = stamp_of(&found);
    if let Some(previous) = previous.filter(|previous| previous.stamp == stamp) {
        return Some(Arc::clone(previous));
    }
    let session = read_json(&file).filter(Value::is_object)?;
    let (subjects, more) = subjects_of(kinds, &session);
    let started_at = session.get("startedAt").and_then(Value::as_str);
    Some(Arc::new(SessionFile {
        stamp,
        mtime_ms: mtime_ms(&found),
        pid: session.get("pid").and_then(pid_of),
        started_at: started_at.map(|at| clip(at, MAX_NAME)),
        subjects,
        more,
    }))
}

// The state of one target: the file's, unless lines of the target came after the last session_start. Then the last line,
// unless one of them was a target_reconnect: the file counts again once it is newer than that line, and the lines after
// the reconnect come on top of it; while it is older, only those lines count, else connecting.
fn state_of(subject: &Subjected, tally: &Tally, file_time: f64) -> &'static str {
    let Some(lines) = tally.targets.get(&subject.key) else {
        return subject.state;
    };
    match lines.reconnect_at {
        None => lines.last,
        Some(Some(at)) if file_time > at as f64 => lines.after.unwrap_or(subject.state),
        Some(_) => lines.after.unwrap_or("connecting"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TargetView {
    pub kind: String,
    pub own: Option<Own>,
    pub name: String,
    pub state: &'static str,
    pub other_rules: bool,
}

pub(crate) struct View {
    /// Only the recorded answers of Node are compared with it.
    #[cfg_attr(not(test), expect(dead_code))]
    pub project: Option<String>,
    pub word: &'static str,
    /// Of the session file while the session runs.
    pub pid: Option<i32>,
    pub started_at: Option<String>,
    /// While the session runs, at most MAX_TARGETS, and `more_targets` says how many more the file has.
    pub targets: Vec<TargetView>,
    pub more_targets: usize,
    /// The calls since the last session_start of the log, each once, and the ts of the last.
    pub calls: u64,
    pub last_call: Option<String>,
    cache: Cache,
}

// What a view read, for the next call.
#[cfg(test)]
impl View {
    /// What a session file would make of a view, for the tests of what reads one.
    pub(crate) fn stand_in(word: &'static str, pid: Option<i32>, targets: Vec<TargetView>) -> View {
        View {
            project: None,
            word,
            pid,
            started_at: Some("2026-01-02T00:00:00Z".to_owned()),
            targets,
            more_targets: 0,
            calls: 0,
            last_call: None,
            cache: Cache::default(),
        }
    }
}

#[derive(Default)]
struct Cache {
    log: Option<Arc<LogState>>,
    file: Option<Arc<SessionFile>>,
    answered: Option<bool>,
}

pub(crate) struct ViewOptions<'a> {
    /// The names of the projects that run in this start.
    pub here: HashSet<Option<String>>,
    /// The view of the call before for this project: then only what is new in the log is read.
    pub last: Option<&'a View>,
    /// How long the control socket may take to answer.
    pub wait: Duration,
    /// The control socket is asked again only when the session file changed since `last`: it takes 8 connections, and
    /// agents need them.
    pub ask_once: bool,
    /// A tally that the caller feeds from every line of the log, in order: then the log is not read here.
    pub tally: Option<&'a Tally>,
}

impl Default for ViewOptions<'_> {
    fn default() -> Self {
        ViewOptions {
            here: HashSet::new(),
            last: None,
            wait: CONTROL_WAIT,
            ask_once: false,
            tally: None,
        }
    }
}

// The views of a session file, each with `other_rules` against the target of the same kind and name of the valid
// inventory file: a record that such a file does not have, or any record when the file is not valid, runs with other
// rules than the file has.
fn targets_of(file: &SessionFile, tally: &Tally, project: &Project) -> Vec<TargetView> {
    let in_file: HashMap<(&str, &str), &Object> = project
        .targets
        .iter()
        .filter_map(|t| Some(((t.item.kind.as_str(), t.name.as_deref()?), t.item.target.as_ref()?)))
        .collect();
    file.subjects
        .iter()
        .map(|subject| {
            let target = in_file.get(&(subject.kind.as_str(), subject.name.as_str()));
            let other_rules = subject
                .rules
                .as_ref()
                .is_some_and(|rules| target.is_none_or(|target| rules_of(&Value::Object((*target).clone())) != *rules));
            TargetView {
                kind: subject.kind.clone(),
                own: subject.own.clone(),
                name: subject.name.clone(),
                state: state_of(subject, tally, file.mtime_ms),
                other_rules,
            }
        })
        .collect()
}

// Whether the control socket of a running start answers within `wait`. The line sent is empty, which is no request: the
// server answers that it could not read it, and does nothing. A path too long for a socket has no server.
async fn control_answers(own: &Env, wait: Duration) -> bool {
    let Ok(socket) = paths::control_socket_path(own) else {
        return false;
    };
    let ask = async {
        let mut conn = UnixStream::connect(socket).await?;
        conn.write_all(b"\n").await?;
        conn.read(&mut [0]).await
    };
    matches!(tokio::time::timeout(wait, ask).await, Ok(Ok(read)) if read > 0)
}

// The word of a session: running here for a project of this start; for a session that runs, closing after a CLOSING
// line, else running elsewhere when its control socket answers, else running, takes no requests. A session file that
// does not run is stopped. Without a session file the log tells: opening elsewhere after an OPENING line, unless every
// target of that start was SKIPPED and it cannot be at the first servers of its tunnels; closing after a CLOSING line,
// unless the pid of its READY is no process; else stopped.
fn word_of(kinds: &Kinds, project: &Project, tally: &Tally, file: Option<&SessionFile>) -> &'static str {
    if file.is_some() {
        return words::STOPPED;
    }
    let marker = tally.marker.as_deref();
    if marker == Some("target_opening") {
        let ended = attempt_ended(tally) && !may_tunnel_later(kinds, tally, project);
        return if ended { words::STOPPED } else { words::OPENING };
    }
    if marker != Some("session_closing") {
        return words::STOPPED;
    }
    let runs = tally.pid.as_ref().is_none_or(|pid| pid_of(pid).is_some_and(pid_alive));
    if runs { words::CLOSING } else { words::STOPPED }
}

/// `sessionView`.
pub(crate) async fn session_view(kinds: &Kinds, env: &Env, project: &Project, options: ViewOptions<'_>) -> View {
    let own = paths::with_project(env, project.name.as_deref());
    let cache = options.last.map(|last| &last.cache);
    let log = options.tally.is_none().then(|| {
        let file = paths::audit_log_path(&own).unwrap_or_default();
        scan_log(&file, cache.and_then(|cache| cache.log.as_ref()))
    });
    let none = Tally::default();
    let tally = options.tally.or(log.as_ref().map(|log| &log.tally)).unwrap_or(&none);
    let before = cache.and_then(|cache| cache.file.as_ref());
    let file = session_file(kinds, &own, before);
    // What the control socket answered for this very session file, kept for ask_once.
    let unchanged = file
        .as_ref()
        .zip(before)
        .is_some_and(|(now, then)| Arc::ptr_eq(now, then));
    let mut answered = cache.filter(|_| unchanged).and_then(|cache| cache.answered);
    // A session runs while the process of its file lives (signal 0), unless the log says that it ended: CLOSED comes
    // after its file is removed, so such a file is left over, and its pid may be that of another process now.
    let running = file
        .as_deref()
        .filter(|file| file.pid.is_some_and(pid_alive) && tally.marker.as_deref() != Some("session_end"));
    let word = if options.here.contains(&project.name) {
        words::HERE
    } else if running.is_some() {
        if tally.marker.as_deref() == Some("session_closing") {
            words::CLOSING
        } else {
            let answers = match answered.filter(|_| options.ask_once) {
                Some(answers) => answers,
                None => control_answers(&own, options.wait).await,
            };
            answered = Some(answers);
            if answers { words::ELSEWHERE } else { words::NO_REQUESTS }
        }
    } else {
        word_of(kinds, project, tally, file.as_deref())
    };
    View {
        project: project.name.clone(),
        word,
        pid: running.and_then(|file| file.pid),
        started_at: running.and_then(|file| file.started_at.clone()),
        targets: running.map_or_else(Vec::new, |file| targets_of(file, tally, project)),
        more_targets: running.map_or(0, |file| file.more),
        calls: tally.calls,
        last_call: tally.last_call.clone(),
        cache: Cache { log, file, answered },
    }
}

/// `sessionTargets`: the targets of the session file of a project whose pid lives, at once and without the log: what the
/// web page needs before its first view. None without such a file.
pub(crate) fn session_targets(kinds: &Kinds, env: &Env, project: &Project) -> Vec<TargetView> {
    let own = paths::with_project(env, project.name.as_deref());
    let file = session_file(kinds, &own, None).filter(|file| file.pid.is_some_and(pid_alive));
    file.map_or_else(Vec::new, |file| targets_of(&file, &Tally::default(), project))
}

#[cfg(test)]
#[path = "data_tests.rs"]
mod tests;

#[cfg(test)]
impl Project {
    /// This project as a copy of the JavaScript object holds it: the same targets, and no inventory.
    pub(crate) fn copied(&self, error: &str) -> Project {
        let targets = self.targets.iter().map(|t| Target {
            name: t.name.clone(),
            own: t.own.clone(),
            item: t.item.clone(),
            tunnel: t.tunnel,
            written: None,
        });
        Project {
            name: self.name.clone(),
            file: String::new(),
            log_file: String::new(),
            stamp: None,
            error: Some(error.into()),
            targets: targets.collect(),
            inventory: None,
        }
    }

    /// A project of a recorded call: its targets as written there, and no inventory, as in the replay of Node.
    pub(crate) fn recorded(value: &Value) -> Project {
        let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        let targets = value["targets"].as_array().unwrap().iter().map(|t| Target {
            name: text(t, "name"),
            own: text(t, "label")
                .zip(text(t, "base"))
                .map(|(label, base)| Own { label, base }),
            item: Item {
                kind: text(t, "kind").unwrap(),
                base: text(t, "base"),
                target: t["target"].as_object().cloned(),
                raw: t["raw"].as_object().cloned(),
                forward: text(t, "forward"),
            },
            tunnel: t["tunnel"] == true,
            written: None,
        });
        Project {
            name: text(value, "name"),
            file: String::new(),
            log_file: String::new(),
            stamp: None,
            error: text(value, "error"),
            targets: targets.collect(),
            inventory: None,
        }
    }
}
