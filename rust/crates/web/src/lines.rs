//! src/web/lines.js: the lines that leave the page process: each is built here, field by field, from values of known
//! types. No function here copies an object that it is given, so a field that a file, a log entry or a later version adds
//! never goes out by itself. The list of the lines and their fields stands at the top of state.rs.

use ksp_base::Object;
use ksp_base::audit::{http_status_of, status_color};
use ksp_base::js::{self, Units};
use ksp_base::text::clip;
use serde_json::Value;

use crate::fields::HIDDEN;

/// The longest text of a cell of the log in the stream and in older lines; a longer one is cut and ends in …, and the
/// whole text, up to RECORD_MAX, comes with one record.
pub(crate) const CELL_MAX: usize = 3500;

// The longest text of a whole record, and of any other text sent.
const RECORD_MAX: usize = 32 * 1024;
const NAME_MAX: usize = 200;
const MAX_ITEMS: usize = 1000;
// The most keys of the JSON tree of a target, and the most levels.
const JSON_KEYS: usize = 1000;
const JSON_DEPTH: usize = 6;

// The fields of an entry that one record shows beside its cells, each only when it has the type it should.
const DETAIL_TEXTS: [&str; 10] = [
    "event",
    "rule",
    "ruleAt",
    "rulesVersion",
    "decision",
    "short",
    "reason",
    "from",
    "client",
    "callId",
];
const DETAIL_NUMBERS: [&str; 4] = ["exitCode", "durationMs", "stdoutBytes", "stderrBytes"];

// An object of the pairs, its keys in this order.
fn object<const N: usize>(pairs: [(&str, Value); N]) -> Value {
    Value::Object(pairs.into_iter().map(|(key, value)| (key.to_owned(), value)).collect())
}

// A field of an object; null when there is none.
fn get<'a>(value: &'a Value, key: &str) -> &'a Value {
    value.get(key).unwrap_or(&Value::Null)
}

// A text clipped to max characters, and ending in … when it was cut. The cut is at a character: a pair of code units
// that make one character (an emoji) is never split.
fn clip_chars(value: &str, max: usize) -> String {
    let units = Units::new(value);
    if units.len() <= max {
        return value.to_owned();
    }
    let end = max - 1;
    let high = units.at(end - 1).is_some_and(|unit| (0xd800..=0xdbff).contains(&unit));
    format!("{}…", units.text(0, if high { end - 1 } else { end }))
}

// A text clipped to max, or null when it is no text.
fn text(value: &Value, max: usize) -> Value {
    value.as_str().map_or(Value::Null, |text| clip(text, max).into())
}

fn name(value: &Value) -> Value {
    text(value, NAME_MAX)
}

// A whole number, or None.
fn whole_number(value: &Value) -> Option<f64> {
    value.as_f64().filter(|number| number.fract() == 0.0)
}

// A whole number of at least 0, else 0.
fn count(value: &Value) -> Value {
    whole_number(value)
        .filter(|number| *number >= 0.0)
        .map_or(0.into(), |_| value.clone())
}

fn whole(value: &Value) -> Value {
    whole_number(value).map_or(Value::Null, |_| value.clone())
}

fn flag(value: &Value) -> Value {
    (value == &Value::Bool(true)).into()
}

// The first MAX_ITEMS items of a list, none for what is no list.
fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten().take(MAX_ITEMS)
}

fn mapped(value: &Value, one: impl Fn(&Value) -> Value) -> Value {
    items(value).map(one).collect::<Vec<_>>().into()
}

fn texts(value: &Value, max: usize) -> Value {
    let texts = items(value).map(|one| text(one, max));
    texts.filter(|one| !one.is_null()).collect::<Vec<_>>().into()
}

fn kind_name(item: &Value) -> Value {
    object([("kind", name(get(item, "kind"))), ("name", name(get(item, "name")))])
}

pub(crate) fn hello_line(told: &Value) -> Value {
    object([("t", "hello".into()), ("stopping", flag(get(told, "stopping")))])
}

/// The absolute paths of node and of the ksproxy script, for the Full paths view of Agents only.
pub(crate) fn paths_line(paths: &Value) -> Value {
    object([
        ("t", "paths".into()),
        ("node", text(get(paths, "node"), RECORD_MAX)),
        ("bin", text(get(paths, "bin"), RECORD_MAX)),
    ])
}

pub(crate) fn projects_line(projects: &Value) -> Value {
    object([
        ("t", "projects".into()),
        ("names", texts(get(projects, "names"), NAME_MAX)),
        ("problem", flag(get(projects, "problem"))),
    ])
}

pub(crate) fn project_line(p: &Value) -> Value {
    object([
        ("t", "project".into()),
        ("project", name(get(p, "project"))),
        ("word", name(get(p, "word"))),
        ("own", flag(get(p, "own"))),
        ("error", name(get(p, "error"))),
        ("startedAt", text(get(p, "startedAt"), 64)),
        ("calls", count(get(p, "calls"))),
        ("lastCall", text(get(p, "lastCall"), 64)),
        ("more", count(get(p, "more"))),
        ("targets", mapped(get(p, "targets"), kind_name)),
        ("forwards", texts(get(p, "forwards"), NAME_MAX)),
    ])
}

// The rows of `fields_of` and the rules of `rules_of`, as they are given: texts only.
fn field_row(row: &Value) -> Value {
    object([
        ("name", name(get(row, "name"))),
        ("value", text(get(row, "value"), RECORD_MAX)),
    ])
}

fn rule_rows(rules: &Value) -> Value {
    if rules.is_null() {
        return Value::Null;
    }
    object([
        ("allow", texts(get(rules, "allow"), RECORD_MAX)),
        ("block", texts(get(rules, "block"), RECORD_MAX)),
    ])
}

// The tree of `json_of`, built value by value: an object has its keys (at most JSON_KEYS in all, down to JSON_DEPTH
// levels), a list has its texts, a text is cut to RECORD_MAX, a number and a boolean stay, and any other value is HIDDEN.
fn json_value(value: &Value, room: &mut usize, depth: usize) -> Value {
    match value {
        Value::String(text) => clip_chars(text, RECORD_MAX).into(),
        Value::Bool(_) | Value::Number(_) => value.clone(),
        Value::Array(_) => texts(value, RECORD_MAX),
        Value::Object(fields) if depth < JSON_DEPTH => {
            let taken: Vec<_> = fields.iter().take(*room).collect();
            *room -= taken.len();
            let kept = taken
                .into_iter()
                .map(|(key, one)| (clip_chars(key, NAME_MAX), json_value(one, room, depth + 1)));
            Value::Object(kept.collect())
        }
        _ => HIDDEN.into(),
    }
}

fn json_tree(tree: &Value) -> Value {
    let mut room = JSON_KEYS;
    if tree.is_object() {
        json_value(tree, &mut room, 0)
    } else {
        Value::Null
    }
}

pub(crate) fn target_line(t: &Value) -> Value {
    let mut line = object([
        ("t", "target".into()),
        ("project", name(get(t, "project"))),
        ("kind", name(get(t, "kind"))),
        ("name", name(get(t, "name"))),
        ("description", text(get(t, "description"), RECORD_MAX)),
        ("state", name(get(t, "state"))),
        ("since", text(get(t, "since"), 64)),
        ("otherRules", flag(get(t, "otherRules"))),
        ("running", count(get(t, "running"))),
        ("fields", mapped(get(t, "fields"), field_row)),
        ("rules", rule_rows(get(t, "rules"))),
        ("json", json_tree(get(t, "json"))),
    ]);
    // Only for a target of an own kind: the label of the kind that the page treats it as. It stands after kind.
    if let (Some(like), Value::Object(line)) = (t.get("like"), &mut line) {
        let at = line
            .keys()
            .position(|key| key == "kind")
            .map_or(line.len(), |at| at + 1);
        line.shift_insert(at, "like".into(), text(like, NAME_MAX));
    }
    line
}

pub(crate) fn forward_line(f: &Value) -> Value {
    object([
        ("t", "forward".into()),
        ("project", name(get(f, "project"))),
        ("name", name(get(f, "name"))),
        ("description", text(get(f, "description"), RECORD_MAX)),
        ("port", whole(get(f, "port"))),
        ("state", name(get(f, "state"))),
    ])
}

fn at(list: &Value, index: usize) -> &Value {
    list.get(index).unwrap_or(&Value::Null)
}

fn bucket(one: &Value) -> Value {
    object([
        ("at", whole(at(one, 0))),
        ("allowed", count(at(one, 1))),
        ("denied", count(at(one, 2))),
    ])
}

fn rule_count(one: &Value) -> Value {
    object([
        ("rule", name(at(one, 0))),
        ("allowed", count(at(one, 1))),
        ("denied", count(at(one, 2))),
    ])
}

// Every item of a list, however many: the counts are bounded by the hours, minutes and rules that there are.
fn every(list: &Value, one: fn(&Value) -> Value) -> Value {
    list.as_array()
        .into_iter()
        .flatten()
        .map(one)
        .collect::<Vec<_>>()
        .into()
}

pub(crate) fn counts_line(c: &Value) -> Value {
    object([
        ("t", "counts".into()),
        ("project", name(get(c, "project"))),
        ("kind", name(get(c, "kind"))),
        ("name", name(get(c, "name"))),
        ("hours", every(get(c, "hours"), bucket)),
        ("minutes", every(get(c, "minutes"), bucket)),
        ("rules", every(get(c, "rules"), rule_count)),
    ])
}

// The cells of `log_fields`, of an entry after bare, with the colour of `status_color`; the command cut to max.
fn cells_of(cells: &Value, max: usize) -> Vec<(String, Value)> {
    let command = get(cells, "command").as_str().unwrap_or_default();
    let status = get(cells, "status");
    let color = match status.as_str().and_then(status_color) {
        Some("32") => "green".into(),
        Some("33") => "yellow".into(),
        Some("31") => "red".into(),
        _ => Value::Null,
    };
    let cell = |key: &str, max: usize| (key.to_owned(), text(get(cells, key), max));
    vec![
        cell("time", 16),
        cell("date", 16),
        cell("kind", 64),
        cell("name", NAME_MAX),
        cell("target", NAME_MAX),
        cell("status", 64),
        ("color".into(), color),
        cell("duration", 32),
        ("command".into(), clip_chars(command, max).into()),
        ("cut".into(), (js::len(command) > max).into()),
    ]
}

// The line of `head`, then the cells.
fn with_cells(head: Value, cells: &Value, max: usize) -> Object {
    let mut line = match head {
        Value::Object(head) => head,
        _ => Object::new(),
    };
    line.extend(cells_of(cells, max));
    line
}

/// One line of the log: the place of its line in the file (device:inode:offset), its time in ms, and its cells.
pub(crate) fn log_line(line: &Value) -> Value {
    let ms = get(line, "ms");
    let head = object([
        ("t", "log".into()),
        ("project", name(get(line, "project"))),
        ("at", text(get(line, "at"), 64)),
        ("ms", if ms.is_number() { ms.clone() } else { Value::Null }),
    ]);
    Value::Object(with_cells(head, get(line, "cells"), CELL_MAX))
}

pub(crate) fn unlog_line(line: &Value) -> Value {
    object([
        ("t", "unlog".into()),
        ("project", name(get(line, "project"))),
        ("at", text(get(line, "at"), 64)),
    ])
}

fn detail_of(entry: &Object) -> Value {
    let mut detail = Object::new();
    for key in DETAIL_TEXTS {
        if let Some(value) = entry.get(key).and_then(Value::as_str) {
            detail.insert(key.into(), clip(value, RECORD_MAX).into());
        }
    }
    for key in DETAIL_NUMBERS {
        if let Some(value) = entry.get(key).filter(|value| value.is_number()) {
            detail.insert(key.into(), value.clone());
        }
    }
    if let Some(status) = http_status_of(entry) {
        detail.insert("httpStatus".into(), status.into());
    }
    if let Some(timed_out) = entry.get("timedOut").and_then(Value::as_bool) {
        detail.insert("timedOut".into(), timed_out.into());
    }
    if let Some(review) = entry.get("review").filter(|review| review.is_object()) {
        let review = object([
            ("certainty", text(get(review, "certainty"), 64)),
            ("reason", text(get(review, "reason"), RECORD_MAX)),
        ]);
        detail.insert("review".into(), review);
    }
    Value::Object(detail)
}

/// One whole record: an entry after bare, its cells whole, and its detail.
pub(crate) fn record_line(line: &Value) -> Value {
    let head = object([
        ("t", "record".into()),
        ("project", name(get(line, "project"))),
        ("at", text(get(line, "at"), 64)),
    ]);
    let mut record = with_cells(head, get(line, "cells"), RECORD_MAX);
    let none = Object::new();
    record.insert(
        "detail".into(),
        detail_of(get(line, "entry").as_object().unwrap_or(&none)),
    );
    Value::Object(record)
}

fn secret_item(item: &Value) -> Value {
    let mut out = Object::new();
    out.insert("name".into(), name(get(item, "name")));
    for key in ["env", "file"] {
        if get(item, key) == &Value::Bool(true) {
            out.insert(key.into(), true.into());
        }
    }
    out.insert("source".into(), name(get(item, "source")));
    out.insert("since".into(), text(get(item, "since"), 64));
    out.insert("state".into(), name(get(item, "state")));
    out.insert("usedBy".into(), mapped(get(item, "usedBy"), kind_name));
    Value::Object(out)
}

pub(crate) fn secrets_line(s: &Value) -> Value {
    object([
        ("t", "secrets".into()),
        ("project", name(get(s, "project"))),
        ("known", flag(get(s, "known"))),
        ("items", mapped(get(s, "items"), secret_item)),
    ])
}

fn remembered_item(item: &Value) -> Value {
    object([
        ("name", name(get(item, "name"))),
        ("since", text(get(item, "since"), 64)),
    ])
}

pub(crate) fn remembered_line(line: &Value) -> Value {
    let items = get(line, "items");
    let items = if items.is_null() {
        Value::Null
    } else {
        mapped(items, remembered_item)
    };
    object([("t", "remembered".into()), ("items", items)])
}

fn client_line(client: &Value) -> Value {
    let open = count(get(client, "open"));
    object([
        ("from", text(get(client, "from"), 64)),
        ("client", text(get(client, "client"), 64)),
        ("connected", (open.as_f64().is_some_and(|open| open > 0.0)).into()),
        ("lastCall", text(get(client, "lastCall"), 64)),
        ("calls", count(get(client, "calls"))),
        ("wrong", count(get(client, "wrong"))),
        ("projects", texts(get(client, "projects"), 64)),
    ])
}

/// The listener of listen.json, and the state and dates of its token: never its digest.
pub(crate) fn listener_line(line: &Value) -> Value {
    let record = get(line, "record");
    if record.is_null() {
        return object([("t", "listener".into()), ("on", false.into())]);
    }
    let token = get(line, "token");
    let token = object([
        ("state", name(get(token, "state"))),
        ("created", text(get(token, "created"), 64)),
        ("expires", text(get(token, "expires"), 64)),
    ]);
    object([
        ("t", "listener".into()),
        ("on", true.into()),
        ("addresses", texts(get(record, "addresses"), NAME_MAX)),
        ("tls", flag(get(record, "tls"))),
        ("token", token),
        ("clients", mapped(get(record, "clients"), client_line)),
    ])
}

#[cfg(test)]
#[path = "lines_tests.rs"]
mod tests;
