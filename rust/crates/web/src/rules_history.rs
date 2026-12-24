//! src/rules-history.js: logs/rules.jsonl of a project. Only `start` writes it; it is only shown, nothing decides by it.
//!
//! The file is in the state folder, never the config folder, mode 0600, one JSON line for each change of the rules of a
//! target: `{ts, kind, name, v, allow, block, version}`, where v is the version id of `rules_id`, allow and block are the
//! lists of the target and version is that of ksproxy. It holds no host, port, user or any other field of a target.

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions, Permissions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ksp_base::checks::address_hidden;
use ksp_base::js::{path, system_error};
use ksp_base::own::is_own_name_shape;
use ksp_base::rules_id::{block_list, is_rules_id, rule_at_place, rules_id};
use ksp_base::time::{iso_string, now_ms};
use ksp_base::traits::Kinds;
use ksp_base::{Env, Object, audit, js, paths};
use ksp_inventory::inventory::Inventory;
use ksp_wire::log_format::RuleFinder;
use serde_json::Value;

const RULES_FILE: &str = "rules.jsonl";
/// A history larger than this is compacted at start.
const COMPACT_BYTES: u64 = 1024 * 1024;
/// The most of the end of the file that is read.
const READ_BYTES: u64 = 16 * 1024 * 1024;
/// The most files whose records are kept in memory.
const CACHED_FILES: usize = 32;

/// The rules of one version id, and the first start that wrote them.
pub struct RuleSet {
    pub allow: Value,
    pub block: Value,
    pub ts: String,
    pub version: String,
}

struct Record {
    ts: String,
    kind: String,
    name: String,
    v: String,
    allow: Value,
    block: Value,
    version: String,
}

impl Record {
    /// The line of the file as a value, its keys in the order that they are written in.
    fn to_value(&self) -> Value {
        let text = |text: &str| Value::from(text);
        let mut line = Object::new();
        for (key, value) in [
            ("ts", text(&self.ts)),
            ("kind", text(&self.kind)),
            ("name", text(&self.name)),
            ("v", text(&self.v)),
            ("allow", self.allow.clone()),
            ("block", self.block.clone()),
            ("version", text(&self.version)),
        ] {
            // A list that a target does not have is left out, as JSON.stringify leaves out what is undefined.
            if !(key == "allow" && value.is_null()) {
                line.insert(key.into(), value);
            }
        }
        Value::Object(line)
    }

    fn line(&self) -> String {
        format!("{}\n", js::stringify(&self.to_value()))
    }

    fn is_of(&self, kind: &str, name: &str) -> bool {
        self.kind == kind && self.name == name
    }

    fn rules(&self) -> RuleSet {
        RuleSet {
            allow: self.allow.clone(),
            block: self.block.clone(),
            ts: self.ts.clone(),
            version: self.version.clone(),
        }
    }
}

// One line of the file as a record: None for a line that is not JSON, lacks a field, has a field of the wrong type, or
// whose v is not the id of its own kind and lists, so that no line can give other lists to an id. Whether there is a
// kind of that name is the reader's to ask.
fn record_of(line: &str) -> Option<Record> {
    let Ok(Value::Object(record)) = js::parse(line) else {
        return None;
    };
    let text = |key: &str| record.get(key).and_then(Value::as_str).map(str::to_owned);
    let allow = record
        .get("allow")
        .filter(|allow| **allow == "any" || allow.is_array())?;
    let block = record.get("block").filter(|block| block.is_array())?;
    let one = Record {
        ts: text("ts")?,
        kind: text("kind")?,
        name: text("name")?,
        v: text("v")?,
        allow: allow.clone(),
        block: block.clone(),
        version: text("version")?,
    };
    let id = rules_id(&one.kind, Some(&one.allow), Some(&one.block));
    (is_rules_id(&one.v) && id.as_deref() == Some(&one.v)).then_some(one)
}

// The records of the text of a history file, in its order.
fn parse_records(text: &str) -> Vec<Record> {
    let lines = text.split('\n').filter(|line| !js::trim(line).is_empty());
    lines.filter_map(record_of).collect()
}

// The text of the last READ_BYTES of the file; when that is not the whole file, from the first whole line.
fn read_tail(file: &str) -> io::Result<String> {
    let mut open = File::open(file)?;
    let size = open.metadata()?.len();
    let from = size.saturating_sub(READ_BYTES);
    open.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    open.take(size - from).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let cut = if from == 0 {
        0
    } else {
        text.find('\n').map_or(0, |at| at + 1)
    };
    Ok(text.get(cut..).unwrap_or_default().to_owned())
}

/// `rulesHistoryPath`: of the state folder of the run, or of the project of the environment.
fn history_path(env: &Env) -> Result<String, String> {
    Ok(path::join(&[&paths::log_dir(env)?, RULES_FILE]))
}

// The file, its inode, size and time of change, and what was read of it; the oldest first.
type Cached = (String, (u64, u64, i64, i64), Arc<Vec<Record>>);

static CACHE: Mutex<Vec<Cached>> = Mutex::new(Vec::new());

fn cache() -> MutexGuard<'static, Vec<Cached>> {
    CACHE.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
fn cache_len() -> usize {
    cache().len()
}

// The records of a history file, oldest first, read again only when the file changed; none when it cannot be read.
fn history_records(file: &str) -> Arc<Vec<Record>> {
    let Ok(found) = std::fs::metadata(file) else {
        return Arc::default();
    };
    let stamp = (found.ino(), found.size(), found.mtime(), found.mtime_nsec());
    if let Some((_, _, records)) = cache().iter().find(|(kept, at, _)| kept == file && *at == stamp) {
        return Arc::clone(records);
    }
    let Ok(text) = read_tail(file) else {
        return Arc::default();
    };
    let records = Arc::new(parse_records(&text));
    let mut kept = cache();
    kept.retain(|(other, ..)| other != file);
    if kept.len() >= CACHED_FILES {
        kept.remove(0);
    }
    kept.push((file.to_owned(), stamp, Arc::clone(&records)));
    records
}

// A kind of ksproxy, or one with the shape of the name of an own kind: the file of a project can have lost it since.
fn is_known(kinds: &Kinds, kind: &str) -> bool {
    kinds.by_key(kind).is_some() || is_own_name_shape(kind)
}

// The records of the history of `env` that a reader of the kind sees.
fn records_of(kinds: &Kinds, env: &Env, kind: &str) -> Option<Arc<Vec<Record>>> {
    if !is_known(kinds, kind) {
        return None;
    }
    Some(history_records(&history_path(env).ok()?))
}

/// `latestRules`: the newest rules of the target in the history, and their version id.
pub fn latest_rules(kinds: &Kinds, env: &Env, kind: &str, name: &str) -> Option<(RuleSet, String)> {
    let records = records_of(kinds, env, kind)?;
    let record = records.iter().rev().find(|one| one.is_of(kind, name))?;
    Some((record.rules(), record.v.clone()))
}

// `rulesAt`, for a target whose name may be no text. An id names lists, not a target: when the target has no record of
// it (it was renamed), the first record of the same kind and id stands in.
fn set_at(kinds: &Kinds, env: &Env, kind: &str, name: Option<&str>, v: &str) -> Option<RuleSet> {
    let records = records_of(kinds, env, kind)?;
    let same = || records.iter().filter(|one| one.kind == kind && one.v == v);
    let named = same().find(|one| Some(one.name.as_str()) == name);
    named.or_else(|| same().next()).map(Record::rules)
}

/// `rulesAt`.
pub fn rules_at(kinds: &Kinds, env: &Env, kind: &str, name: &str, v: &str) -> Option<RuleSet> {
    set_at(kinds, env, kind, Some(name), v)
}

// The text of a rule, as `describeRule` of src/kinds/mcp/rules.js writes it, with what it throws on as None. A text
// rule is itself.
pub(crate) fn rule_text(rule: &Value) -> Option<String> {
    let rule = match rule {
        Value::String(text) => return Some(text.clone()),
        other => other.as_object()?,
    };
    let named = rule.get("arguments").filter(|named| !named.is_null())?;
    let empty = match named {
        Value::Object(named) => named.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::String(text) => text.is_empty(),
        _ => true,
    };
    let tool = match rule.get("tool") {
        Some(Value::Null) if empty => return None,
        Some(tool) => js::try_to_text(tool)?,
        None => "undefined".into(),
    };
    Some(if empty {
        tool
    } else {
        format!("{tool} {}", js::stringify(named))
    })
}

fn text_of_place(kinds: &Kinds, env: &Env, kind: &str, name: Option<&str>, v: &str, rule_at: &str) -> Option<String> {
    let (list, index) = rule_at_place(rule_at)?;
    let rules = set_at(kinds, env, kind, name, v)?;
    let list = if list == "block" { &rules.block } else { &rules.allow };
    rule_text(list.as_array()?.get(usize::try_from(index).ok()?)?)
}

/// `ruleTextAt`.
pub fn rule_text_at(kinds: &Kinds, env: &Env, kind: &str, name: &str, v: &str, rule_at: &str) -> Option<String> {
    text_of_place(kinds, env, kind, Some(name), v, rule_at)
}

/// `ruleLookup(env)`: what the log readers take as `ruleText`.
pub fn rule_lookup(kinds: Arc<Kinds>, env: &Env) -> RuleFinder {
    let env = env.clone();
    Arc::new(move |kind: &str, name: &Value, v: &Value, rule_at: &str| {
        text_of_place(&kinds, &env, kind, name.as_str(), v.as_str()?, rule_at)
    })
}

// The version ids that the audit log files of a folder name in rulesVersion: the current file and the rotated ones.
fn named_versions(dir: &str) -> HashSet<String> {
    const FIELD: &str = "\"rulesVersion\":\"";
    let mut named = HashSet::new();
    for name in std::iter::once("audit.log".into()).chain(audit::rotated_logs(dir)) {
        let Ok(bytes) = std::fs::read(path::join(&[dir, &name])) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        for piece in text.split(FIELD).skip(1) {
            if let Some((id, _)) = piece.split_once('"')
                && is_rules_id(id)
            {
                named.insert(id.to_owned());
            }
        }
    }
    named
}

// The records kept by a compaction, in their order: the newest of each target, and the first record of each target and
// version id that a log file still names.
fn compacted<'a>(records: &'a [Record], named: &HashSet<String>) -> Vec<&'a Record> {
    let mut newest = HashMap::new();
    for (i, record) in records.iter().enumerate() {
        newest.insert((&record.kind, &record.name), i);
    }
    let mut seen = HashSet::new();
    let kept = records.iter().enumerate().filter(|(i, record)| {
        newest.get(&(&record.kind, &record.name)) == Some(i)
            || (named.contains(&record.v) && seen.insert((&record.kind, &record.name, &record.v)))
    });
    kept.map(|(_, record)| record).collect()
}

// Every text in a value: its strings, and the keys of its objects.
fn texts_of<'a>(value: &'a Value, texts: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => texts.push(text),
        Value::Array(items) => items.iter().for_each(|item| texts_of(item, texts)),
        Value::Object(object) => {
            for (key, item) in object {
                texts.push(key);
                texts_of(item, texts);
            }
        }
        _ => {}
    }
}

// Whether the lists of a target hold a piece of its address (baseUrl or url) that the log shows as [hidden]. Such a
// target gets no record, so that the history never holds what the log hides.
fn holds_hidden(target: &Object) -> bool {
    let mut addresses = ["baseUrl", "url"].iter().filter_map(|key| target.get(*key)?.as_str());
    let Some(address) = addresses.next() else {
        return false;
    };
    let hidden = address_hidden(address);
    let mut texts = Vec::new();
    for list in ["allow", "block"] {
        if let Some(list) = target.get(list) {
            texts_of(list, &mut texts);
        }
    }
    texts
        .iter()
        .any(|text| hidden.iter().any(|piece| text.contains(piece.as_str())))
}

// Whether the next record can be appended as it is: a torn last line (a crash in the middle of a write) does not end in
// a newline, and the record must not be glued to it. A missing or empty file needs none.
fn ends_in_newline(file: &str) -> io::Result<bool> {
    let Ok(mut open) = File::open(file) else {
        return Ok(true);
    };
    if open.metadata()?.len() == 0 {
        return Ok(true);
    }
    let mut last = [0];
    open.seek(SeekFrom::End(-1))?;
    open.read_exact(&mut last)?;
    Ok(last == *b"\n")
}

// recordRules of the targets of an inventory, with the time and the limit that the tests give.
fn record_with(
    kinds: &Kinds,
    env: &Env,
    targets: &Object,
    version: &str,
    now: i64,
    limit: u64,
) -> Result<usize, String> {
    let file = history_path(env)?;
    let failed = |step: &'static str| {
        let file = file.clone();
        move |error: io::Error| match step {
            // A read and a write name no file.
            "read" | "write" => system_error(&error, step, &[]),
            _ => system_error(&error, step, &[&file]),
        }
    };
    let there = std::path::Path::new(&file).exists();
    let mut records = Vec::new();
    if there {
        records = parse_records(&read_tail(&file).map_err(failed("read"))?);
        records.retain(|record| is_known(kinds, &record.kind));
        if std::fs::metadata(&file).map_err(failed("stat"))?.len() > limit {
            let named = named_versions(&path::dirname(&file));
            let text: String = compacted(&records, &named).into_iter().map(Record::line).collect();
            paths::write_file_atomic(&file, text.as_bytes(), || true)?;
            records = parse_records(&text);
        }
    }
    let newest: HashMap<(&str, &str), &str> = records
        .iter()
        .map(|record| ((record.kind.as_str(), record.name.as_str()), record.v.as_str()))
        .collect();
    let ts = iso_string(now);
    let mut lines = Vec::new();
    for kind in kinds.iter() {
        let key = kind.names().key;
        let list = targets.get(key).and_then(Value::as_array);
        for target in list.into_iter().flatten().filter_map(Value::as_object) {
            let name = target.get("name").and_then(Value::as_str).unwrap_or_default();
            let v = rules_id(key, target.get("allow"), target.get("block")).unwrap_or_default();
            if newest.get(&(key, name)) == Some(&v.as_str()) || holds_hidden(target) {
                continue;
            }
            let record = Record {
                ts: ts.clone(),
                kind: key.into(),
                name: name.into(),
                v,
                allow: target.get("allow").cloned().unwrap_or_default(),
                block: block_list(target.get("block").unwrap_or(&Value::Null)),
                version: version.into(),
            };
            lines.push(record.line());
        }
    }
    if !lines.is_empty() {
        let torn = !ends_in_newline(&file).map_err(failed("read"))?;
        let text = format!("{}{}", if torn { "\n" } else { "" }, lines.concat());
        let mut open = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&file)
            .map_err(failed("open"))?;
        open.write_all(text.as_bytes()).map_err(failed("write"))?;
        open.set_permissions(Permissions::from_mode(0o600))
            .map_err(failed("chmod"))?;
    }
    Ok(lines.len())
}

/// `recordRules`: once at a start; the number of records written. An error is the one WARN of start.
pub fn record_rules(kinds: &Kinds, env: &Env, inventory: &Inventory, version: &str) -> Result<usize, String> {
    let kinds = inventory.kinds(kinds);
    record_with(&kinds, env, inventory.targets(), version, now_ms(), COMPACT_BYTES)
}

#[cfg(test)]
#[path = "rules_history_tests.rs"]
mod tests;
