//! src/audit.js: the audit log, its rotation, and the fields of a log line.

use crate::js::{self, path, system_error};
use crate::own;
use crate::paths::PROJECT_DEFAULT;
use crate::text::{clip, sanitize_for_terminal};
use crate::time;
use crate::traits::{Kind, Kinds};
use crate::{Env, Object};
use serde_json::Value;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::sync::{Mutex, PoisonError};

/// A log over this size is rotated.
pub const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
/// How many rotated files are kept.
pub const ROTATED_KEEP: usize = 5;
/// The width of a line when the one given is none.
pub const DEFAULT_WIDTH: u64 = 240;
/// The kind column of the lines of a port of the owner, which is no kind.
pub const PORT_KIND: &str = "fwd";
/// The entries of `ksproxy portforward`.
pub const PORT_OPEN_EVENT: &str = "portforward_open";
/// The entry of a closed port.
pub const PORT_CLOSE_EVENT: &str = "portforward_close";

/// The entry with its long texts cut to the limits of the log.
pub fn clip_entry(entry: &Object) -> Object {
    let mut out = entry.clone();
    let limits = [
        ("target", 64),
        ("command", 2000),
        ("reason", 500),
        ("short", 120),
        ("message", 2000),
        ("description", 200),
    ];
    for (key, max) in limits {
        if let Some(Value::String(text)) = out.get_mut(key) {
            *text = clip(text, max);
        }
    }
    if let Some(Value::Array(args)) = out.get_mut("args") {
        args.truncate(50);
        for arg in args {
            if let Value::String(text) = arg {
                *text = clip(text, 500);
            }
        }
    }
    out
}

// Held from the look at the end of the log until the line is written: a caller of this process would take the line
// that another is writing for one that stopped half way, and put an empty line behind it.
static APPENDING: Mutex<()> = Mutex::new(());

/// Writes one line of the log, mode 0600, with `ts` now when the entry has none. The error is the finished text.
pub fn append_audit(file: &str, entry: &Object) -> Result<(), String> {
    let mut line = Object::new();
    line.insert("ts".into(), time::iso_string(time::now_ms()).into());
    line.extend(clip_entry(entry));
    let _appending = APPENDING.lock().unwrap_or_else(PoisonError::into_inner);
    let mut log = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .mode(0o600)
        .open(file)
        .map_err(|error| system_error(&error, "open", &[file]))?;
    // A write that stopped half way (a full disk, a kill) left no line end: the new line starts one of its own.
    let length = log.metadata().map_or(0, |found| found.len());
    let mut last = *b"\n";
    if let Some(at) = length.checked_sub(1) {
        log.read_at(&mut last, at).ok();
    }
    let start = if last == *b"\n" { "" } else { "\n" };
    log.write_all(format!("{start}{}\n", js::stringify(&line.into())).as_bytes())
        .map_err(|error| system_error(&error, "write", &[]))
}

/// The rotated files of the folder, the newest first.
pub fn rotated_logs(dir: &str) -> Vec<String> {
    let mut logs: Vec<((u64, u64), String)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            Some((rotated_order(&name)?, name))
        })
        .collect();
    logs.sort_by(|a, b| b.cmp(a));
    logs.into_iter().map(|(_, name)| name).collect()
}

// Removes the old name, unless it holds a new file by now.
fn remove_if_same(file: &str, target: &str) -> io::Result<()> {
    let inode = |path: &str| std::fs::symlink_metadata(path).map(|found| (found.dev(), found.ino()));
    if inode(file)? == inode(target)? {
        std::fs::remove_file(file)?;
    }
    Ok(())
}

/// Renames the file to a rotated name of the time `when` (milliseconds), with -2, -3 when the name is taken.
pub fn move_to_rotated(file: &str, dir: &str, when: i64) -> Result<String, String> {
    let at = time::utc(when);
    let base = format!(
        "audit-{:04}{:02}{:02}-{:02}{:02}{:02}",
        at.year, at.month, at.day, at.hour, at.minute, at.second
    );
    let mut n = 1u64;
    loop {
        let name = if n == 1 {
            format!("{base}.log")
        } else {
            format!("{base}-{n}.log")
        };
        let target = path::join(&[dir, &name]);
        n += 1;
        // A link does not replace what is there, as a rename would when two processes rotate in the same second.
        let moved = match std::fs::hard_link(file, &target) {
            Ok(()) => remove_if_same(file, &target),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            // A file system without links.
            Err(_) if !std::path::Path::new(&target).exists() => std::fs::rename(file, &target),
            Err(_) => continue,
        };
        return moved
            .map(|()| target.clone())
            .map_err(|error| system_error(&error, "rename", &[file, &target]));
    }
}

/// Removes the rotated files but the newest five.
pub fn prune_rotated(dir: &str) {
    for name in rotated_logs(dir).into_iter().skip(ROTATED_KEEP) {
        // One that cannot be removed does not stop the others.
        std::fs::remove_file(path::join(&[dir, &name])).ok();
    }
}

/// Rotates a log over `max_bytes` and prunes; the new path, or None when nothing was moved.
pub fn rotate_audit(file: &str, max_bytes: u64, now: i64, after_rename: impl FnOnce(&str)) -> Option<String> {
    if std::fs::metadata(file).ok()?.len() <= max_bytes {
        return None;
    }
    let dir = path::dirname(file);
    let target = move_to_rotated(file, &dir, now).ok()?;
    after_rename(&target);
    prune_rotated(&dir);
    Some(target)
}

/// Moves the logs that an earlier version kept in the session folder to the log folder.
pub fn adopt_old_logs(session_dir: &str, file: &str) {
    let current = path::join(&[session_dir, "audit.log"]);
    let dir = path::dirname(file);
    for old in [path::join(&[session_dir, "audit.log.1"]), current.clone()] {
        // Not there, or not movable: it is left.
        let Ok(found) = std::fs::symlink_metadata(&old) else {
            continue;
        };
        if !found.is_file() {
            continue;
        }
        if old == current && !std::path::Path::new(file).exists() {
            std::fs::rename(&old, file).ok();
        } else {
            let since = found
                .modified()
                .ok()
                .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
            let when = since
                .and_then(|since| i64::try_from(since.as_millis()).ok())
                .unwrap_or_default();
            move_to_rotated(&old, &dir, when).ok();
        }
    }
    prune_rotated(&dir);
}

/// The entries of a log that are JSON objects, each with its line.
pub fn read_audit_entries(file: &str) -> Vec<(Object, String)> {
    let Ok(bytes) = std::fs::read(file) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    let lines = text.split('\n').filter(|raw| !js::trim(raw).is_empty());
    lines
        .filter_map(|raw| match js::parse_lossy(raw) {
            Ok(Value::Object(entry)) => Some((entry, raw.to_owned())),
            _ => None,
        })
        .collect()
}

/// HH:MM:SS of a `ts` in local time, or dashes.
pub fn clock(ts: Option<&Value>) -> String {
    clock_with(ts, time::local)
}

/// How long a call took, as a log line writes it; empty for what is no time.
pub fn format_duration(ms: &Value) -> String {
    let Some(ms) = ms.as_f64().filter(|ms| *ms >= 0.0) else {
        return String::new();
    };
    if ms < 60_000.0 {
        return format!("{}s", js::to_fixed1(ms / 1000.0));
    }
    let total = (ms / 1000.0).floor();
    let seconds = js::number_text(total % 60.0);
    format!(
        "{}m{}s",
        js::number_text((total / 60.0).floor()),
        js::pad_start(&seconds, 2, "0")
    )
}

/// How a log line is printed on a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamOptions {
    pub width: u64,
    pub color: bool,
}

/// `columns`: of a terminal; None for a stream that is no terminal.
pub fn log_options_for(is_tty: bool, columns: Option<u64>, env: &Env) -> StreamOptions {
    if !is_tty {
        return StreamOptions {
            width: DEFAULT_WIDTH,
            color: false,
        };
    }
    let width = columns.filter(|columns| *columns > 0).unwrap_or(120);
    let color = !env.contains_key("NO_COLOR") && env.get("TERM").is_none_or(|term| term != "dumb");
    StreamOptions { width, color }
}

/// The colour of a status word, or None.
pub fn status_color(status: &str) -> Option<&'static str> {
    const GREEN: &str = "32";
    const YELLOW: &str = "33";
    const RED: &str = "31";
    if let [b'1'..=b'5', b'0'..=b'9', b'0'..=b'9'] = status.as_bytes() {
        return Some(if status.starts_with('2') { GREEN } else { YELLOW });
    }
    if status.starts_with("exit ") {
        return Some(YELLOW);
    }
    match status {
        "ok" | "OK" | "UP" | "READY" | "REVIEW" => Some(GREEN),
        "TIMEOUT" | "ERROR" | "WARN" | "SKIPPED" => Some(YELLOW),
        "DENIED" | "DOWN" | "FAIL" => Some(RED),
        _ => None,
    }
}

/// The text of the rule `rule_at` of a target from the rules history, or None.
pub type RuleText<'a> = dyn Fn(&str, &Value, &Value, &str) -> Option<String> + 'a;

/// The rule of a call as a reader shows it, or None.
pub fn rule_shown(kinds: &Kinds, entry: &Object, rule_text: Option<&RuleText>) -> Option<String> {
    let Some(rule_at) = entry.get("ruleAt").and_then(Value::as_str) else {
        return entry.get("rule").map(js::to_text);
    };
    let key = call_kind(kinds, entry).key;
    let part = |name: &str| entry.get(name).unwrap_or(&Value::Null);
    let text = rule_text.and_then(|find| find(key, part("target"), part("rulesVersion"), rule_at));
    Some(text.map_or_else(|| rule_at.to_owned(), |text| format!("{rule_at} {text}")))
}

/// The status code of the web answer of a call entry, a whole number from 100 to 599.
pub fn http_status_of(entry: &Object) -> Option<u64> {
    entry
        .get("httpStatus")
        .and_then(Value::as_u64)
        .filter(|code| (100..=599).contains(code))
}

/// The text of an UP entry that has its count: the description of the target and the count.
pub fn up_text(entry: &Object) -> String {
    let count = present(entry, "count").map(js::to_text).unwrap_or_default();
    match entry.get("description").and_then(Value::as_str) {
        Some(description) if !description.is_empty() => format!("{description}, {count}"),
        _ => count,
    }
}

/// The text with each space and each sign outside plain ASCII written as `\uXXXX`.
pub fn plain_ascii(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for unit in text.encode_utf16() {
        match u8::try_from(unit) {
            Ok(b @ b'!'..=b'~') => out.push(char::from(b)),
            _ => out.push_str(&format!("\\u{unit:04x}")),
        }
    }
    out
}

/// What `log_fields` is asked for.
#[derive(Default, Clone, Copy)]
pub struct FieldOptions<'a> {
    /// None is the default project.
    pub project: Option<&'a str>,
    /// The run has several projects.
    pub several: bool,
    pub verbose: bool,
    /// The entry is a line that a target says, `{ ts, kind, target, text }`.
    pub said: bool,
    /// The command as it is, with nothing added.
    pub plain: bool,
    pub rule_text: Option<&'a RuleText<'a>>,
    pub id: Option<&'a str>,
}

/// The cleaned text of every field of a log line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fields {
    pub id: Option<String>,
    pub time: String,
    pub date: String,
    pub kind: String,
    pub project: String,
    pub target: String,
    pub name: String,
    pub status: String,
    pub duration: String,
    pub command: String,
}

impl Fields {
    /// The fields as the JavaScript writes them.
    pub fn to_object(&self) -> Object {
        let mut object = Object::new();
        let id = self.id.iter().map(|id| ("id", id));
        let fields = [
            ("time", &self.time),
            ("date", &self.date),
            ("kind", &self.kind),
            ("project", &self.project),
            ("target", &self.target),
            ("name", &self.name),
            ("status", &self.status),
            ("duration", &self.duration),
            ("command", &self.command),
        ];
        for (key, value) in id.chain(fields) {
            object.insert(key.into(), value.as_str().into());
        }
        object
    }
}

/// The fields of the line of an entry, or None for an event that has no line.
pub fn log_fields(kinds: &Kinds, entry: &Object, options: FieldOptions) -> Option<Fields> {
    log_fields_with(kinds, entry, options, time::local)
}

type Local = fn(i64) -> time::Broken;

const MAX_FROM: usize = 64;

// A value that is there and not null, as `??` takes it.
fn present<'a>(entry: &'a Object, key: &str) -> Option<&'a Value> {
    entry.get(key).filter(|value| !value.is_null())
}

// The text of `entry[key] ?? other`, cleaned for the terminal.
fn cleaned(entry: &Object, key: &str, other: &str) -> Option<String> {
    let text = present(entry, key).map_or_else(|| Some(other.to_owned()), js::try_to_text)?;
    Some(sanitize_for_terminal(&text))
}

// The time order of the name of a rotated file: the stamp and the number, or None for another name.
fn rotated_order(name: &str) -> Option<(u64, u64)> {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let rest = name.strip_prefix("audit-")?.strip_suffix(".log")?;
    let (day, rest) = rest.split_once('-')?;
    let (time, number) = rest
        .split_once('-')
        .map_or((rest, None), |(time, number)| (time, Some(number)));
    if day.len() != 8 || time.len() != 6 || !digits(day) || !digits(time) || number.is_some_and(|n| !digits(n)) {
        return None;
    }
    let stamp = format!("{day}{time}").parse().ok()?;
    Some((stamp, number.map_or(1, |n| n.parse().unwrap_or(u64::MAX))))
}

fn clock_with(ts: Option<&Value>, local: Local) -> String {
    let at = ts.and_then(time::date_ms).map(local);
    at.map_or_else(
        || "--:--:--".into(),
        |at| format!("{:02}:{:02}:{:02}", at.hour, at.minute, at.second),
    )
}

// The local date, the year at least four signs; ten dashes for a time that is no date.
fn day_with(ts: Option<&Value>, local: Local) -> String {
    let at = ts.and_then(time::date_ms).map(local);
    at.map_or_else(
        || "----------".into(),
        |at| {
            format!(
                "{}-{:02}-{:02}",
                js::pad_start(&at.year.to_string(), 4, "0"),
                at.month,
                at.day
            )
        },
    )
}

fn names_kind(entry: &Object, kind: &dyn Kind) -> bool {
    let named = entry.get("kind").and_then(Value::as_str);
    named.is_some_and(|named| named == kind.names().label || named == kind.names().key)
}

// The kinds of ksproxy, whatever kinds of the owner the list holds: a line needs no inventory.
fn of_ksproxy(kinds: &Kinds) -> impl Iterator<Item = &dyn Kind> {
    kinds.iter().filter(|kind| kind.base_key() == kind.names().key)
}

// `kind` of an entry when it has the shape of the label of an own kind and is none of ksproxy's.
fn own_label<'a>(kinds: &Kinds, entry: &'a Object) -> Option<&'a str> {
    let label = entry.get("kind").and_then(Value::as_str)?;
    (own::is_own_label_shape(label) && !own::is_kind_label(kinds, label)).then_some(label)
}

// The kind of a call, as far as a line shows it.
struct CallKind<'a> {
    key: &'a str,
    label: String,
    detail_key: &'static str,
    /// None for an own kind.
    kind: Option<&'a dyn Kind>,
}

// The line of an own kind says by its tool, NAME_exec, that it is one, before its label is looked at: the inventory can
// have lost the kind since. Else the kind is found by the tool or the `kind` of the entry, else it is ssh.
fn call_kind<'a>(kinds: &'a Kinds, entry: &'a Object) -> CallKind<'a> {
    let tool = entry.get("tool").and_then(Value::as_str);
    if let Some(name) = tool.and_then(|tool| own::own_name_of_tool(kinds, tool)) {
        let written = entry.get("kind").and_then(Value::as_str);
        // A label of ksproxy, which ksproxy never writes on such a line, gives way to the first signs of the own name.
        let label = if written.is_some_and(|label| own::is_kind_label(kinds, label)) {
            own::default_label(name)
        } else {
            own_label(kinds, entry).unwrap_or("--").to_owned()
        };
        return CallKind {
            key: name,
            label,
            detail_key: "command",
            kind: None,
        };
    }
    let other = of_ksproxy(kinds)
        .find(|kind| kind.names().key != "ssh" && (tool == Some(kind.tool().name) || names_kind(entry, *kind)));
    let kind = other.or_else(|| kinds.by_key("ssh"));
    CallKind {
        key: kind.map_or("ssh", |kind| kind.names().key),
        label: kind.map_or("ssh", |kind| kind.names().label).to_owned(),
        detail_key: kind.map_or("command", |kind| kind.tool().detail_key),
        kind,
    }
}

// The command of a call; with `plain`, only that.
fn call_detail(kinds: &Kinds, entry: &Object, options: &FieldOptions) -> Option<String> {
    let kind = call_kind(kinds, entry);
    let raw = entry.get(kind.detail_key);
    let text = match raw {
        Some(Value::Array(words)) => {
            let one = |word: &Value| {
                if word.is_null() {
                    Some(String::new())
                } else {
                    js::try_to_text(word)
                }
            };
            words.iter().map(one).collect::<Option<Vec<_>>>()?.join(" ")
        }
        Some(Value::String(text)) => text.clone(),
        None => String::new(),
        Some(Value::Object(object)) => kind
            .kind
            .and_then(|kind| kind.detail_text(object))
            .unwrap_or_else(|| "(invalid)".into()),
        Some(_) => "(invalid)".into(),
    };
    let text = sanitize_for_terminal(&text);
    if options.plain {
        return Some(text);
    }
    if entry.get("decision").and_then(Value::as_str) == Some("refused") {
        let reason = match (present(entry, "short"), entry.get("reason")) {
            (Some(short), _) => js::try_to_text(short)?,
            (None, Some(reason)) => clip(&js::try_to_text(reason)?, 60),
            (None, None) => return Some(text),
        };
        let bracket = format!("[{}]", clip(&sanitize_for_terminal(&reason), 120));
        return Some(if text.is_empty() {
            bracket
        } else {
            format!("{text}  {bracket}")
        });
    }
    let mut parts = Vec::new();
    let verbose = options.verbose;
    // Without a place, the rule itself is shown, as text.
    if verbose && entry.get("ruleAt").is_none_or(|at| !at.is_string()) {
        entry.get("rule").map_or_else(|| Some(String::new()), js::try_to_text)?;
    }
    if let Some(rule) = verbose.then(|| rule_shown(kinds, entry, options.rule_text)).flatten() {
        parts.push(format!("rule: {}", sanitize_for_terminal(&rule)));
    }
    if let Some(review) = entry
        .get("review")
        .filter(|review| review.is_object() || review.is_array())
    {
        let reason = review.get("reason").filter(|reason| js::is_truthy(reason));
        let reason = match reason {
            Some(reason) => format!(": {}", clip(&sanitize_for_terminal(&js::try_to_text(reason)?), 120)),
            None => String::new(),
        };
        parts.push(format!("model{reason}"));
    }
    for (key, word) in [("stdoutBytes", "out"), ("stderrBytes", "err")] {
        if let Some(bytes) = entry.get(key).and_then(Value::as_f64).filter(|_| verbose) {
            parts.push(format!("{word} {}B", js::number_text(bytes)));
        }
    }
    Some(if parts.is_empty() {
        text
    } else {
        format!("{text}  ({})", parts.join(", "))
    })
}

// The word of the status column of a call.
fn call_status(entry: &Object) -> Option<String> {
    if entry.get("decision").and_then(Value::as_str) == Some("refused") {
        return Some("DENIED".into());
    }
    if present(entry, "spawnError").is_some() {
        return Some("ERROR".into());
    }
    if entry.get("timedOut").is_some_and(js::is_truthy) {
        return Some("TIMEOUT".into());
    }
    let exit = entry.get("exitCode").and_then(Value::as_f64);
    if let Some(code) = http_status_of(entry)
        && exit == Some(if code < 300 { 0.0 } else { 1.0 })
    {
        return Some(code.to_string());
    }
    if exit == Some(0.0) {
        return Some("ok".into());
    }
    Some(clip(&format!("exit {}", cleaned(entry, "exitCode", "?")?), 12))
}

fn lifecycle_status(event: &str) -> Option<&'static str> {
    Some(match event {
        "target_opening" => "OPENING",
        "target_reconnect" => "REOPEN",
        "target_up" | "target_recovered" => "UP",
        "target_skipped" => "SKIPPED",
        "target_warn" => "WARN",
        "target_review" => "REVIEW",
        "target_down" => "DOWN",
        "session_start" => "READY",
        "session_exposed" => "EXPOSED",
        "session_unexposed" => "CLOSED",
        "session_closing" => "CLOSING",
        "session_end" => "CLOSED",
        "doctor_ok" => "OK",
        "doctor_fail" => "FAIL",
        _ => return None,
    })
}

// The columns of an entry other than the time and the name, and whether the line belongs to a target.
struct Columns {
    kind: String,
    target: String,
    status: String,
    duration: String,
    command: String,
    of_target: bool,
}

fn columns(kind: &str, target: String, status: &str, command: String) -> Columns {
    Columns {
        kind: kind.into(),
        target,
        status: status.into(),
        duration: String::new(),
        command,
        of_target: true,
    }
}

fn entry_columns(kinds: &Kinds, entry: &Object, options: &FieldOptions) -> Option<Columns> {
    let event = present(entry, "event").map_or(Some("call"), Value::as_str)?;
    let target = |key: &str| present(entry, key).map_or_else(|| Some(String::new()), js::try_to_text);
    let mut out = if event == "call" || event == "call_start" {
        // A call_start, written just before an allowed call runs, is STARTED and has no duration.
        let started = event == "call_start";
        let kind = call_kind(kinds, entry).label;
        let status = if started { "STARTED".into() } else { call_status(entry)? };
        let mut out = columns(&kind, target("target")?, &status, call_detail(kinds, entry, options)?);
        if !started && entry.get("decision").and_then(Value::as_str) != Some("refused") {
            out.duration = entry.get("durationMs").map_or_else(String::new, format_duration);
        }
        out
    } else if event == "list" {
        let mut out = columns("--", "agent".into(), "LIST", "list_targets".into());
        out.of_target = false;
        out
    } else if event == PORT_OPEN_EVENT || event == PORT_CLOSE_EVENT {
        // A port for yourself, by its name as a target.
        let status = if event == PORT_OPEN_EVENT { "OPEN" } else { "CLOSED" };
        let detail = format!("ksproxy portforward, pid {}", cleaned(entry, "pid", "?")?);
        columns(PORT_KIND, target("port")?, status, detail)
    } else {
        let status = lifecycle_status(event)?;
        let counted = event == "target_up" && entry.get("count").is_some_and(Value::is_string);
        let detail = if counted {
            sanitize_for_terminal(&up_text(entry))
        } else {
            cleaned(entry, "message", "")?
        };
        if event.starts_with("session_") {
            let mut out = columns("--", "session".into(), status, detail);
            out.of_target = false;
            out
        } else {
            let found = of_ksproxy(kinds)
                .find(|kind| names_kind(entry, *kind))
                .map(|kind| kind.names().label);
            let port = entry.get("kind").and_then(Value::as_str) == Some(PORT_KIND);
            let kind = found.unwrap_or_else(|| {
                if port {
                    PORT_KIND
                } else {
                    own_label(kinds, entry).unwrap_or("--")
                }
            });
            columns(kind, target("target")?, status, detail)
        }
    };
    if !options.plain
        && let Some(from) = entry.get("from").and_then(Value::as_str)
    {
        let from = format!("from {}", clip(&sanitize_for_terminal(from), MAX_FROM));
        out.command = if out.command.is_empty() {
            from
        } else {
            format!("{from}  {}", out.command)
        };
    }
    Some(out)
}

// A line that a target says: the kind, the target and the text, no status and no duration.
fn said_columns(entry: &Object) -> Columns {
    let text = |key: &str| entry.get(key).map_or_else(|| "undefined".into(), js::to_text);
    columns(
        &sanitize_for_terminal(&text("kind")),
        text("target"),
        "",
        sanitize_for_terminal(&text("text")),
    )
}

fn log_fields_with(kinds: &Kinds, entry: &Object, options: FieldOptions, local: Local) -> Option<Fields> {
    // The time is read of the text of `ts`.
    entry.get("ts").map_or_else(|| Some(String::new()), js::try_to_text)?;
    let columns = if options.said {
        said_columns(entry)
    } else {
        entry_columns(kinds, entry, &options)?
    };
    let project = sanitize_for_terminal(options.project.unwrap_or(PROJECT_DEFAULT));
    let target = plain_ascii(&sanitize_for_terminal(&columns.target));
    let name = match options.several {
        true if columns.of_target && !target.is_empty() => format!("{project}/{target}"),
        true => project.clone(),
        false => target.clone(),
    };
    Some(Fields {
        id: options.id.map(Into::into),
        time: clock_with(entry.get("ts"), local),
        date: day_with(entry.get("ts"), local),
        kind: columns.kind,
        project,
        target,
        name,
        status: columns.status,
        duration: columns.duration,
        command: columns.command,
    })
}

#[cfg(test)]
mod tests {
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

    use super::*;
    use crate::answers::{self, Thrown, is_undefined, undefined};
    use crate::js;
    use crate::stand_ins::kinds;
    use crate::time;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;

    fn object(value: &Value) -> Object {
        value.as_object().cloned().unwrap_or_default()
    }

    // The recording ran with TZ=UTC: the times are compared in UTC, whatever zone this machine has.
    fn recorded(value: &Value) -> Value {
        match value {
            Value::Object(entry) => entry
                .iter()
                .filter(|(_, v)| !is_undefined(v))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect::<Object>()
                .into(),
            other => other.clone(),
        }
    }

    #[test]
    fn pure_functions_answer_as_node() {
        answers::check("audit", "clipEntry", |a| Ok(clip_entry(&object(&a[0])).into()));
        answers::check("audit", "formatDuration", |a| Ok(format_duration(&a[0]).into()));
        answers::check("audit", "httpStatusOf", |a| {
            Ok(http_status_of(&object(&recorded(&a[0]))).map_or_else(undefined, Into::into))
        });
        answers::check("audit", "statusColor", |a| {
            Ok(status_color(a[0].as_str().ok_or("not text")?).map_or_else(undefined, Into::into))
        });
        answers::check("audit", "logOptionsFor", |a| {
            let stream = recorded(&a[0]);
            let env: Env = object(&a[1])
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect();
            let got = log_options_for(stream["isTTY"] == true, stream["columns"].as_u64(), &env);
            Ok(json!({"width": got.width, "color": got.color}))
        });
        answers::check("audit", "clock", |a| {
            Ok(clock_with(Some(&a[0]).filter(|v| !is_undefined(v)), time::utc).into())
        });
        answers::check("audit", "logFields", |a| {
            let options = a.get(1).map(recorded).unwrap_or_default();
            let entry = object(&recorded(&a[0]));
            let id = options.get("id").map(js::to_text);
            let given = FieldOptions {
                project: options["project"].as_str(),
                several: options["several"] == true,
                verbose: options["verbose"] == true,
                said: options["said"] == true,
                plain: options["plain"] == true,
                rule_text: None,
                id: id.as_deref(),
            };
            Ok::<_, Thrown>(
                log_fields_with(&kinds(), &entry, given, time::utc).map_or(Value::Null, |f| f.to_object().into()),
            )
        });
    }

    #[test]
    fn functions_of_folders_that_are_gone_answer_as_node() {
        answers::check("audit", "rotatedLogs", |a| {
            Ok(rotated_logs(a[0].as_str().ok_or("no dir")?).into())
        });
        answers::check("audit", "readAuditEntries", |a| {
            Ok(read_audit_entries(a[0].as_str().ok_or("no file")?)
                .into_iter()
                .map(|(entry, raw)| json!({"entry": entry, "raw": raw}))
                .collect::<Vec<_>>()
                .into())
        });
        answers::check("audit", "rotateAudit", |a| {
            Ok(rotate_audit(a[0].as_str().ok_or("no file")?, MAX_LOG_BYTES, 0, |_| {}).map_or(Value::Null, Into::into))
        });
        answers::check("audit", "pruneRotated", |a| {
            prune_rotated(a[0].as_str().ok_or("no dir")?);
            Ok(undefined())
        });
        answers::check("audit", "adoptOldLogs", |a| {
            adopt_old_logs(a[0].as_str().ok_or("no dir")?, a[1].as_str().ok_or("no file")?);
            Ok(undefined())
        });
    }

    fn folder(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("ksp-audit-{}-{name}", tmp_names::tag()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir.to_str().unwrap().to_owned()
    }

    fn names(dir: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn at(text: &str) -> i64 {
        time::date_ms(&json!(text)).unwrap()
    }

    // Calls of one process that write at once: none may take the line that another is writing for one without its end.
    #[test]
    fn lines_written_at_once_stand_each_on_its_own() {
        let dir = folder("at-once");
        let entry = object(&json!({"tool": "ssh_exec", "args": ["x".repeat(500), "y".repeat(500)]}));
        for round in 0..500 {
            let file = format!("{dir}/audit-{round}.log");
            std::thread::scope(|threads| {
                for _ in 0..10 {
                    threads.spawn(|| append_audit(&file, &entry).unwrap());
                }
            });
            let text = std::fs::read_to_string(&file).unwrap();
            let lines: Vec<&str> = text.split_terminator('\n').collect();
            assert!(
                lines.len() == 10 && lines.iter().all(|line| line.starts_with('{') && line.ends_with('}')),
                "round {round}: {} lines, {} empty",
                lines.len(),
                lines.iter().filter(|line| line.is_empty()).count()
            );
            std::fs::remove_file(&file).unwrap();
        }
    }

    // src/audit.js: the events of `ksproxy expose`.
    #[test]
    fn a_session_that_is_exposed_and_no_longer_has_its_status() {
        assert_eq!(lifecycle_status("session_exposed"), Some("EXPOSED"));
        assert_eq!(lifecycle_status("session_unexposed"), Some("CLOSED"));
    }

    // test/audit.test.js and audit-extra.test.js: appendAudit, readAuditEntries
    #[test]
    fn a_line_is_appended_with_its_time_and_read_back() {
        let dir = folder("append");
        let file = format!("{dir}/audit.log");
        append_audit(&file, &object(&json!({"tool": "ssh_exec", "target": "web1"}))).unwrap();
        append_audit(
            &file,
            &object(&json!({"ts": "2026-01-01T00:00:00.000Z", "args": [1, null, "x".repeat(600)]})),
        )
        .unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        let text = std::fs::read_to_string(&file).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[0].starts_with("{\"ts\":\"20") && lines[0].ends_with(",\"tool\":\"ssh_exec\",\"target\":\"web1\"}"),
            "{}",
            lines[0]
        );
        assert!(lines[1].starts_with("{\"ts\":\"2026-01-01T00:00:00.000Z\",\"args\":[1,null,\"xxx"));
        std::fs::write(&file, "{\"a\":1}\nnot json\n\n[1]\n\"x\"\n \u{feff}\n{\"b\":2}\n").unwrap();
        let entries: Vec<Value> = read_audit_entries(&file).into_iter().map(|(e, _)| e.into()).collect();
        assert_eq!(entries, [json!({"a": 1}), json!({"b": 2})]);
        assert!(
            append_audit(&format!("{dir}/no/audit.log"), &Object::new())
                .unwrap_err()
                .starts_with("ENOENT: no such file or directory, open '")
        );
    }

    // test/audit-rotate.test.js
    // test/audit.test.js and test/audit-extra.test.js: what a line keeps of a long text, counted in UTF-16 units.
    #[test]
    fn a_long_text_of_a_line_is_cut_at_the_limit_of_its_field() {
        let dir = folder("caps");
        let file = format!("{dir}/audit.log");
        let mut args = vec![json!(1), Value::Null, json!("x".repeat(600))];
        args.extend((0..60).map(Value::from));
        let fields = [
            ("target", 64),
            ("command", 2000),
            ("reason", 500),
            ("short", 120),
            ("message", 2000),
            ("description", 200),
        ];
        let mut entry = object(&json!({"event": "call", "count": "c".repeat(3000), "args": args}));
        for (key, max) in fields {
            entry.insert(key.to_owned(), "y".repeat(max + 500).into());
        }
        append_audit(&file, &entry).unwrap();
        let read = read_audit_entries(&file).remove(0).0;
        let units = |value: &Value| value.as_str().unwrap().encode_utf16().count();
        for (key, max) in fields {
            assert_eq!(units(&read[key]), max, "{key}");
            assert!(read[key].as_str().unwrap().ends_with('…'), "{key}");
        }
        assert_eq!((&read["args"][0], &read["args"][1]), (&json!(1), &Value::Null));
        assert_eq!(units(&read["args"][2]), 500);
        assert!(read["args"][2].as_str().unwrap().ends_with('…'));
        assert_eq!(read["args"].as_array().unwrap().len(), 50);
        // A field without a limit is kept whole.
        assert_eq!(units(&read["count"]), 3000);
    }

    #[test]
    fn a_log_over_the_limit_is_renamed_and_five_are_kept() {
        assert_eq!((MAX_LOG_BYTES, ROTATED_KEEP), (5 * 1024 * 1024, 5));
        let dir = folder("rotate");
        let file = format!("{dir}/audit.log");
        let noon = at("2026-11-21T12:34:56.789Z");
        std::fs::write(&file, [b'a'; 1024]).unwrap();
        assert_eq!(rotate_audit(&file, 1024, noon, |_| panic!("moved")), None);
        assert_eq!(rotate_audit(&format!("{dir}/nope"), 1, noon, |_| {}), None);
        let mut moved = Vec::new();
        for _ in 0..3 {
            std::fs::write(&file, [b'a'; 2048]).unwrap();
            let mut told = None;
            let target = rotate_audit(&file, 1024, noon, |t| told = Some(t.to_owned())).unwrap();
            assert_eq!(told.as_deref(), Some(target.as_str()));
            moved.push(target.rsplit('/').next().unwrap().to_owned());
        }
        assert_eq!(
            moved,
            [
                "audit-20261121-123456.log",
                "audit-20261121-123456-2.log",
                "audit-20261121-123456-3.log"
            ]
        );
        moved.reverse();
        assert_eq!(rotated_logs(&dir), moved);
        let others = [
            "notes.txt",
            "audit-old.log",
            "audit-20261121-100000.log.bak",
            "audit.log.1",
            "audit-2026112-100000.log",
            "xaudit-20261121-100000.log",
        ];
        for name in others {
            std::fs::write(format!("{dir}/{name}"), name).unwrap();
        }
        for name in [
            "audit-20261121-123456-10.log",
            "audit-20261121-090000.log",
            "audit-20261121-080000.log",
            "audit-20261121-070000.log",
        ] {
            std::fs::write(format!("{dir}/{name}"), "x").unwrap();
        }
        prune_rotated(&dir);
        assert_eq!(
            rotated_logs(&dir),
            [
                "audit-20261121-123456-10.log",
                "audit-20261121-123456-3.log",
                "audit-20261121-123456-2.log",
                "audit-20261121-123456.log",
                "audit-20261121-090000.log"
            ]
        );
        assert_eq!(names(&dir).len(), others.len() + 5);
        // A rotated name that cannot be removed, here a folder, does not stop the pruning.
        std::fs::create_dir(format!("{dir}/audit-20261121-090001.log")).unwrap();
        std::fs::write(format!("{dir}/audit-20261121-060000.log"), "x").unwrap();
        prune_rotated(&dir);
        assert_eq!(names(&dir).len(), others.len() + 5);
    }

    // A full disk or a kill in the middle of a write leaves half a line: the next one is not lost with it.
    #[test]
    fn a_line_after_a_half_line_is_read() {
        let dir = folder("half");
        let file = format!("{dir}/audit.log");
        std::fs::write(&file, "{\"a\":1}\n{\"ha").unwrap();
        append_audit(&file, &object(&json!({"b": 2}))).unwrap();
        append_audit(&file, &object(&json!({"c": 3}))).unwrap();
        let entries = read_audit_entries(&file);
        assert_eq!(entries.len(), 3);
        assert_eq!((&entries[1].0["b"], &entries[2].0["c"]), (&json!(2), &json!(3)));
        assert!(!std::fs::read_to_string(&file).unwrap().contains("\n\n"));
    }

    #[test]
    fn logs_rotated_at_the_same_second_do_not_replace_each_other() {
        let dir = folder("race");
        let when = at("2026-11-21T12:00:00Z");
        for round in 0..100 {
            let into = format!("{dir}/{round}");
            std::fs::create_dir(&into).unwrap();
            let start = std::sync::Barrier::new(4);
            std::thread::scope(|scope| {
                for n in 0..4 {
                    let (into, start) = (&into, &start);
                    scope.spawn(move || {
                        let file = format!("{into}/from-{n}");
                        std::fs::write(&file, "x").unwrap();
                        start.wait();
                        move_to_rotated(&file, into, when).unwrap();
                    });
                }
            });
            assert_eq!(names(&into).len(), 4, "round {round}");
        }
    }

    fn put(file: &str, text: &str, when: &str) {
        std::fs::write(file, text).unwrap();
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_millis(at(when) as u64);
        std::fs::File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }

    // test/audit-rotate.test.js: a log that cannot be renamed stays where it is.
    #[test]
    fn a_log_that_cannot_be_renamed_is_left_and_nothing_is_told() {
        use std::os::unix::fs::PermissionsExt;
        let dir = folder("kept");
        let file = format!("{dir}/audit.log");
        std::fs::write(&file, [b'a'; 2048]).unwrap();
        // Root writes into a folder of mode 500 all the same.
        // SAFETY: getuid takes nothing and cannot fail.
        #[allow(unsafe_code)]
        let root = unsafe { libc::getuid() } == 0;
        if root {
            return;
        }
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        let moved = rotate_audit(&file, 1024, at("2026-11-21T12:34:56Z"), |_| panic!("moved"));
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(moved, None);
        assert_eq!(names(&dir), ["audit.log"]);
    }

    // test/audit-rotate.test.js: old files modified in the same second keep their order, and after the old files are
    // taken over the newest five are kept.
    #[test]
    fn old_logs_of_one_second_keep_their_order_and_only_the_newest_five_stay() {
        let base = folder("adopt-order");
        let (session, logs) = (format!("{base}/session"), format!("{base}/logs"));
        std::fs::create_dir_all(&session).unwrap();
        std::fs::create_dir_all(&logs).unwrap();
        let file = format!("{logs}/audit.log");
        put(&file, "new", "2026-11-20T10:00:00Z");
        put(&format!("{session}/audit.log.1"), "first", "2026-11-01T10:00:00Z");
        put(&format!("{session}/audit.log"), "second", "2026-11-01T10:00:00Z");
        adopt_old_logs(&session, &file);
        let rotated = rotated_logs(&logs);
        let text = |name: &String| std::fs::read_to_string(format!("{logs}/{name}")).unwrap();
        assert_eq!(rotated.iter().map(text).collect::<Vec<_>>(), ["second", "first"]);
        // A session folder that is not there changes nothing.
        adopt_old_logs(&format!("{base}/missing"), &file);
        assert_eq!(rotated_logs(&logs), rotated);
        for name in &rotated {
            std::fs::remove_file(format!("{logs}/{name}")).unwrap();
        }
        for hour in 1..=5 {
            put(
                &format!("{logs}/audit-20261120-0{hour}0000.log"),
                "x",
                "2026-11-20T10:00:00Z",
            );
        }
        put(&format!("{session}/audit.log.1"), "old-rotated", "2026-10-30T08:09:10Z");
        adopt_old_logs(&session, &file);
        assert_eq!(rotated_logs(&logs).len(), 5);
        assert!(!std::path::Path::new(&format!("{logs}/audit-20261030-080910.log")).exists());
    }

    // test/audit-rotate.test.js: old files
    #[test]
    fn the_logs_of_an_earlier_version_are_adopted() {
        let base = folder("adopt");
        let (session, logs) = (format!("{base}/session"), format!("{base}/logs"));
        std::fs::create_dir_all(&session).unwrap();
        std::fs::create_dir_all(&logs).unwrap();
        let file = format!("{logs}/audit.log");
        put(&format!("{session}/audit.log.1"), "old-rotated", "2026-10-30T08:09:10Z");
        put(&format!("{session}/audit.log"), "old-current", "2026-11-01T10:00:00Z");
        adopt_old_logs(&session, &file);
        assert_eq!(names(&logs), ["audit-20261030-080910.log", "audit.log"]);
        assert!(names(&session).is_empty());
        put(&format!("{session}/audit.log"), "later", "2026-11-02T10:00:00Z");
        adopt_old_logs(&session, &file);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "old-current");
        assert_eq!(
            rotated_logs(&logs),
            ["audit-20261102-100000.log", "audit-20261030-080910.log"]
        );
        std::fs::create_dir(format!("{session}/audit.log")).unwrap();
        adopt_old_logs(&session, &file);
        assert_eq!(names(&session), ["audit.log"]);
        adopt_old_logs(&format!("{base}/missing"), &file);
    }

    fn line(entry: Value, verbose: bool) -> Option<Fields> {
        log_fields_with(
            &kinds(),
            &object(&entry),
            FieldOptions {
                verbose,
                ..FieldOptions::default()
            },
            time::utc,
        )
    }

    // test/audit.test.js and audit-extra.test.js: what a line shows
    #[test]
    fn a_line_shows_status_and_command() {
        for (entry, kind, status, command) in [
            (
                json!({"tool": "ssh_exec", "command": "uptime", "exitCode": 0}),
                "ssh",
                "ok",
                "uptime",
            ),
            (
                json!({"tool": "ssh_exec", "command": "rm x", "decision": "refused"}),
                "ssh",
                "DENIED",
                "rm x",
            ),
            (
                json!({"tool": "ssh_exec", "decision": "refused", "reason": "not on the list"}),
                "ssh",
                "DENIED",
                "[not on the list]",
            ),
            (
                json!({"tool": "ssh_exec", "command": 42, "exitCode": 0}),
                "ssh",
                "ok",
                "(invalid)",
            ),
            (
                json!({"tool": "kubectl", "args": {"x": 1}, "exitCode": 1}),
                "kube",
                "exit 1",
                "(invalid)",
            ),
            (json!({"tool": "ssh_exec", "command": "df"}), "ssh", "exit ?", "df"),
            (
                json!({"tool": "ssh_exec", "command": "df", "spawnError": "ENOENT"}),
                "ssh",
                "ERROR",
                "df",
            ),
            (
                json!({"tool": "kubectl", "args": ["logs"], "timedOut": true}),
                "kube",
                "TIMEOUT",
                "logs",
            ),
            (
                json!({"kind": "http", "request": {"method": "GET", "path": "/x"}, "httpStatus": 404, "exitCode": 1}),
                "http",
                "404",
                "GET /x",
            ),
            (json!({"event": "target_up"}), "--", "UP", ""),
            (json!({"event": "target_up", "kind": "kubernetes"}), "kube", "UP", ""),
            (
                json!({"event": "target_up", "kind": "fwd", "description": "d", "count": "2 rules"}),
                "fwd",
                "UP",
                "d, 2 rules",
            ),
            (
                json!({"event": "session_end", "message": "m", "from": "192.0.2.1"}),
                "--",
                "CLOSED",
                "from 192.0.2.1  m",
            ),
        ] {
            let got = line(entry.clone(), false).unwrap();
            assert_eq!(
                (got.kind.as_str(), got.status.as_str(), got.command.as_str()),
                (kind, status, command),
                "{entry}"
            );
        }
        assert_eq!(line(json!({"event": "nothing"}), false), None);
        let entry = json!({"tool": "ssh_exec", "command": "df", "exitCode": 0, "rule": "df", "stdoutBytes": 10, "stderrBytes": 2, "review": {}});
        assert_eq!(
            line(entry, true).unwrap().command,
            "df  (rule: df, model, out 10B, err 2B)"
        );
        let found = |kind: &str, _: &Value, _: &Value, at: &str| {
            (kind == "ssh" && at == "allow[0]").then(|| "uptime *".to_owned())
        };
        let entry = object(&json!({"ruleAt": "allow[0]", "rule": "old"}));
        assert_eq!(
            rule_shown(&kinds(), &entry, Some(&found)).as_deref(),
            Some("allow[0] uptime *")
        );
        assert_eq!(rule_shown(&kinds(), &entry, None).as_deref(), Some("allow[0]"));
        assert_eq!(plain_ascii("a b\u{3000}é~!"), "a\\u0020b\\u3000\\u00e9~!");
    }

    // test/own-log.test.js: `kind  status  command` of the line of an entry, with the kinds of ksproxy alone.
    fn shown(entry: Value) -> [String; 3] {
        let got = line(entry, false).unwrap();
        [got.kind, got.status, got.command]
    }

    #[test]
    fn a_call_of_an_own_kind_shows_its_label_and_its_command() {
        let call = |tool: &str, kind: &str| {
            shown(json!({"event": "call", "tool": tool, "kind": kind, "command": "orders list", "exitCode": 0}))
        };
        assert_eq!(call("shop_exec", "shop"), ["shop", "ok", "orders list"]);
        assert_eq!(call("warehouse_exec", "wh"), ["wh", "ok", "orders list"]);
        let refused = json!({"tool": "shop_exec", "kind": "shop", "command": "orders list", "decision": "refused", "short": "not on allowlist"});
        assert_eq!(shown(refused), ["shop", "DENIED", "orders list  [not on allowlist]"]);
        let started = json!({"event": "call_start", "tool": "shop_exec", "kind": "shop", "command": "orders list"});
        assert_eq!(shown(started), ["shop", "STARTED", "orders list"]);
        // The tool decides before the label: http has its request as the text of a call, kube its args.
        assert_eq!(call("httpie_exec", "http"), ["http", "ok", "orders list"]);
        assert_eq!(call("kubectl_exec", "kube"), ["kube", "ok", "orders list"]);
        // A label of ksproxy gives way to the first signs of the own name.
        for kind in ["ssh", "loc", "fwd"] {
            assert_eq!(call("shop_exec", kind)[0], "shop", "{kind}");
        }
        assert_eq!(call("warehouse_exec", "ssh")[0], "ware");
        // The tool of a kind of ksproxy, or a name that no own kind can have, is no own call.
        for tool in [
            "ssh_exec",
            "kafka_exec",
            "kinds_exec",
            "s_exec",
            "Shop_exec",
            "shop_run",
            "_exec",
        ] {
            let own = shown(json!({"tool": tool, "kind": "wh"}));
            assert_eq!(own[0], if tool == "kafka_exec" { "kfk" } else { "ssh" }, "{tool}");
        }
    }

    #[test]
    fn a_label_of_an_own_call_without_the_shape_of_a_label_is_two_dashes() {
        for kind in [
            json!("shops"),
            json!("Shop"),
            json!("a b"),
            json!("a\n"),
            json!(""),
            json!(7),
            Value::Null,
        ] {
            let entry = json!({"tool": "shop_exec", "kind": kind, "command": "orders list", "exitCode": 0});
            assert_eq!(shown(entry), ["--", "ok", "orders list"], "{kind}");
        }
        let entry = json!({"tool": "shop_exec", "command": "orders list", "exitCode": 0});
        assert_eq!(shown(entry)[0], "--");
        // What an own call holds as its command is a text or its words.
        assert_eq!(
            shown(json!({"tool": "shop_exec", "command": {"method": "GET", "path": "/"}}))[2],
            "(invalid)"
        );
    }

    #[test]
    fn a_line_without_a_tool_shows_a_label_that_has_the_shape_of_one() {
        for event in ["target_up", "target_down", "target_opening", "doctor_ok"] {
            for (kind, label) in [
                ("shop", "shop"),
                ("wh", "wh"),
                ("a-1", "a-1"),
                ("bogus", "--"),
                ("Shop", "--"),
                ("1a", "--"),
            ] {
                assert_eq!(shown(json!({"event": event, "kind": kind}))[0], label, "{event} {kind}");
            }
        }
        assert_eq!(shown(json!({"event": "target_up", "kind": ["shop"]}))[0], "--");
    }

    // Node looks at its own list alone: a caller with the kinds of a session or an inventory gets the same line.
    #[test]
    fn a_line_is_the_same_with_the_own_kinds_in_the_list() {
        let session = json!({"kinds": [{"name": "warehouse", "label": "wh"}]});
        let with_own = crate::own::kinds_of_session(&kinds(), &session);
        assert!(with_own.by_key("warehouse").is_some());
        for (entry, label) in [
            (json!({"event": "target_up", "kind": "warehouse"}), "--"),
            (json!({"event": "target_up", "kind": "wh"}), "wh"),
            (json!({"event": "call", "kind": "warehouse", "command": "x"}), "ssh"),
            (json!({"event": "call", "kind": "wh", "command": "x"}), "ssh"),
            (
                json!({"event": "call", "tool": "warehouse_exec", "kind": "wh", "command": "x"}),
                "wh",
            ),
        ] {
            for list in [&kinds(), &with_own] {
                let got = log_fields(list, &object(&entry), FieldOptions::default()).unwrap();
                assert_eq!(got.kind, label, "{entry}");
            }
        }
    }

    #[test]
    fn the_rule_of_an_own_call_is_asked_for_under_the_name_of_its_kind() {
        let entry = object(&json!({
            "tool": "shop_exec", "kind": "sh", "target": "t", "rulesVersion": "v", "ruleAt": "allow[0]",
        }));
        let asked = std::cell::RefCell::new(Vec::new());
        let find = |kind: &str, target: &Value, version: &Value, at: &str| {
            asked.borrow_mut().push(json!([kind, target, version, at]));
            Some("orders list".to_owned())
        };
        assert_eq!(
            rule_shown(&kinds(), &entry, Some(&find)).as_deref(),
            Some("allow[0] orders list")
        );
        assert_eq!(asked.into_inner(), [json!(["shop", "t", "v", "allow[0]"])]);
    }

    #[test]
    fn a_line_in_the_time_of_this_machine_and_the_rarer_forms() {
        assert_eq!(clock(None), "--:--:--");
        assert_eq!(clock(Some(&json!("2026-01-01T00:00:00Z"))).len(), 8);
        let entry = object(&json!({"tool": "kubectl", "args": ["get", null, 1], "exitCode": 0, "from": "192.0.2.1"}));
        let got = log_fields(&kinds(), &entry, FieldOptions::default()).unwrap();
        assert_eq!(got.command, "from 192.0.2.1  get  1");
        let entry = json!({"tool": "ssh_exec", "exitCode": 0, "from": "192.0.2.1"});
        assert_eq!(line(entry, false).unwrap().command, "from 192.0.2.1");
        assert_eq!(status_color("exit 2"), Some("33"));
        assert_eq!(up_text(&object(&json!({"count": "2 rules"}))), "2 rules");
    }

    // A line of the log edited by hand can hold an object with a key "toString": `String()` of Node throws on it, and
    // `ksproxy log` leaves such a line out. The cases, and which of them Node 26 shows, were made with src/audit.js.
    #[test]
    fn a_line_that_node_cannot_write_as_text_is_left_out() {
        let cases = js::parse(include_str!("../tests/data/log-entries-with-tostring.json")).unwrap();
        for (name, shown) in [("left_out", false), ("shown", true)] {
            for case in cases[name].as_array().unwrap() {
                let options = FieldOptions {
                    verbose: case[1] == 1,
                    ..FieldOptions::default()
                };
                let got = log_fields(&kinds(), case[0].as_object().unwrap(), options);
                assert_eq!(got.is_some(), shown, "{case}");
            }
        }
    }
}
