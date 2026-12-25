//! What is read from the logs and shown (src/log-read.js): the rows of ksproxy log, the summary of the calls in
//! ksproxy status, and the order of its lines.

use crate::log_format::{LineOptions, LogPrinter};
use ksp_base::audit::{clock, read_audit_entries, rotated_logs};
use ksp_base::own::kinds_of_session;
use ksp_base::traits::Kinds;
use ksp_base::{Env, Object, checks, js, paths};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[cfg(test)]
mod tests;
mod unnamed;

fn event_is(entry: &Object, event: &str) -> bool {
    entry.get("event").and_then(Value::as_str) == Some(event)
}

/// Whether an entry of the log is a call: an old one has no event.
pub fn is_call(entry: &Object) -> bool {
    !entry.contains_key("event") || event_is(entry, "call")
}

/// An entry of the log as a screen or the web page shows it: an OPENING line without its text, which says where the
/// target leads, so that neither shows a connection, and a search does not find one; and no server named in a message
/// or in the reason of a refusal. Everything else as it is. ksproxy log and the file keep the whole line.
pub fn bare(entry: &Object) -> Object {
    let mut shown = entry.clone();
    for key in ["message", "reason", "short"] {
        if let Some(Value::String(text)) = shown.get_mut(key) {
            *text = unnamed::unnamed(text);
        }
    }
    if event_is(entry, "target_opening") {
        shown.shift_remove("message");
    }
    shown
}

fn call_id(entry: &Object) -> Option<&str> {
    entry.get("callId").and_then(Value::as_str)
}

// Whether an entry is the start of a call whose end is among `ended`.
fn has_ended(entry: &Object, ended: &HashSet<String>) -> bool {
    event_is(entry, "call_start") && call_id(entry).is_some_and(|id| ended.contains(id))
}

/// Which rows `log_rows` gives.
#[derive(Debug, Clone, Copy, Default)]
pub struct RowOptions<'a> {
    /// The refused calls only.
    pub denied: bool,
    /// The entries of this client address only.
    pub from: Option<&'a str>,
    /// The rows are printed as JSON: every one is shown.
    pub json: bool,
}

/// The rows of one log file that log shows, each with its line of the file. `ended` holds the callIds of the calls
/// among the entries read so far, this file's added: a call_start whose callId is among them has its end, and is shown
/// only with --json, which prints every line. Without --json a row that gives no line is left out here, so that -n
/// counts only rows that give a line.
pub fn log_rows(
    file: &str,
    options: RowOptions<'_>,
    printer: &LogPrinter,
    ended: &mut HashSet<String>,
) -> Vec<(Object, String)> {
    let mut rows = read_audit_entries(file);
    ended.extend(
        rows.iter()
            .filter(|(entry, _)| is_call(entry))
            .filter_map(|(entry, _)| call_id(entry).map(str::to_owned)),
    );
    rows.retain(|(entry, _)| {
        let refused = || is_call(entry) && entry.get("decision").and_then(Value::as_str) == Some("refused");
        (!options.denied || refused())
            && options
                .from
                .is_none_or(|from| entry.get("from").and_then(Value::as_str) == Some(from))
            && (options.json || (!has_ended(entry, ended) && printer.line(entry, LineOptions::default()).is_some()))
    });
    rows
}

/// The newest `count` entries of the log of `env` that `shows` takes, oldest first: the current file, then older files
/// while there are not enough, each walked from its end. A call_start whose end was walked already is left out, as
/// `log_rows` does.
pub fn last_rows(env: &Env, count: usize, mut shows: impl FnMut(&Object) -> bool) -> Vec<Object> {
    // Without a state folder there is no log.
    let (Ok(dir), Ok(current)) = (paths::log_dir(env), paths::audit_log_path(env)) else {
        return Vec::new();
    };
    let older = rotated_logs(&dir)
        .into_iter()
        .map(|name| js::path::join(&[&dir, &name]));
    let mut ended = HashSet::new();
    let mut found = Vec::new();
    for file in std::iter::once(current).chain(older) {
        if found.len() == count {
            break;
        }
        for (entry, _) in read_audit_entries(&file).into_iter().rev() {
            if found.len() == count {
                break;
            }
            if is_call(&entry) {
                ended.extend(call_id(&entry).map(str::to_owned));
            }
            if !has_ended(&entry, &ended) && shows(&entry) {
                found.push(entry);
            }
        }
    }
    found.reverse();
    found
}

/// The entries since the session started: the current file, and older files while none of them holds the start.
pub fn session_entries(env: &Env) -> Result<Vec<Object>, String> {
    let read = |file: &str| -> Vec<Object> { read_audit_entries(file).into_iter().map(|(entry, _)| entry).collect() };
    let dir = paths::log_dir(env)?;
    // One list for each file, the newest first: only the one read last is looked through for the start.
    let mut lists = vec![read(&paths::audit_log_path(env)?)];
    let starts = |list: &Vec<Object>| list.iter().any(|entry| event_is(entry, "session_start"));
    for name in rotated_logs(&dir) {
        if lists.last().is_some_and(starts) {
            break;
        }
        lists.push(read(&js::path::join(&[&dir, &name])));
    }
    Ok(lists.into_iter().rev().flatten().collect())
}

/// The line of status on the calls of this session, or None when there was no call. The error is the text that Node
/// throws.
pub fn last_call_summary(env: &Env) -> Result<Option<String>, String> {
    let entries = session_entries(env)?;
    let from = entries
        .iter()
        .rposition(|entry| event_is(entry, "session_start"))
        .map_or(0, |at| at + 1);
    let calls = || entries.iter().skip(from).filter(|entry| is_call(entry));
    let Some(last) = calls().next_back() else {
        return Ok(None);
    };
    let ts = last.get("ts");
    // A time that has no text, as only a log that was edited holds: Node throws.
    if ts.is_some_and(|ts| js::try_to_text(ts).is_none()) {
        return Err("Cannot convert object to primitive value".into());
    }
    let count = calls().count();
    Ok(Some(format!(
        "  last call {} \u{b7} {count} calls this session",
        clock(ts)
    )))
}

/// A target of the selection of `start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Selected<'a> {
    pub kind: &'a str,
    pub name: &'a str,
}

/// The whole selection of start in its order, when `selected` of the session is a list of { kind, name } with a known
/// kind, one of ksproxy or of `kinds` of the session, and a name that passes the rule for target names; else None. A value of the file is never trusted. A kind and
/// name that the list holds twice keep their first place.
pub fn selection_of<'a>(kinds: &Kinds, session: &'a Object) -> Option<Vec<Selected<'a>>> {
    // Which own kinds there are says the session alone, whatever list the caller has.
    let mut kinds = Kinds(kinds.0.clone());
    kinds.0.retain(|kind| kind.base_key() == kind.names().key);
    let written = session.get("kinds").cloned().unwrap_or_default();
    let kinds = kinds_of_session(&kinds, &json!({ "kinds": written }));
    let mut selection = Vec::new();
    let mut seen = HashSet::new();
    for entry in session.get("selected")?.as_array()? {
        let text = |key: &str| entry.get(key).and_then(Value::as_str);
        let one = Selected {
            kind: text("kind").filter(|kind| kinds.by_key(kind).is_some())?,
            name: text("name").filter(|name| checks::is_target_name(name))?,
        };
        if seen.insert(one) {
            selection.push(one);
        }
    }
    Some(selection)
}

/// What a line of status is about.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Subject<'a> {
    /// A record of the targets of the session, of any type.
    Target(&'a Value),
    /// A selected target without a record.
    Skipped(Selected<'a>),
}

// `kind:name` of a record, or None where JavaScript throws.
fn key_of(record: &Value) -> Option<String> {
    let text = |key: &str| {
        record
            .get(key)
            .map_or_else(|| Some("undefined".into()), js::try_to_text)
    };
    (!record.is_null()).then_some(())?;
    Some(format!("{}:{}", text("kind")?, text("name")?))
}

/// What each line of status is about, in order. With a valid selection the order is the selection's, and a record that
/// it does not name comes last; without one it is the order of the targets of the session. None where the JavaScript
/// throws, which status takes for a malformed session: no list of targets, or a record that has no kind and name.
pub fn line_subjects<'a>(kinds: &Kinds, session: &'a Object) -> Option<Vec<Subject<'a>>> {
    let targets = session.get("targets")?.as_array()?;
    let Some(selection) = selection_of(kinds, session) else {
        return Some(targets.iter().map(Subject::Target).collect());
    };
    let mut records: HashMap<String, usize> = HashMap::new();
    for (at, target) in targets.iter().enumerate() {
        records.entry(key_of(target)?).or_insert(at);
    }
    let mut used = HashSet::new();
    let mut subjects = Vec::new();
    for entry in selection {
        let at = records.get(&format!("{}:{}", entry.kind, entry.name));
        let target = at.and_then(|at| Some((*at, targets.get(*at)?)));
        subjects.push(target.map_or(Subject::Skipped(entry), |(at, target)| {
            used.insert(at);
            Subject::Target(target)
        }));
    }
    let others = targets.iter().enumerate().filter(|(at, _)| !used.contains(at));
    subjects.extend(others.map(|(_, target)| Subject::Target(target)));
    Some(subjects)
}
