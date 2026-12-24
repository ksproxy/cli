//! `src/kinds/own.js`: the kinds that the owner defines in the inventory. The kinds of ksproxy are an argument: each
//! reader takes its list from what it reads, the inventory or the session file. The kind itself is made by the command
//! kind (`Kind::own_kind`).

use crate::checks::{self, Checked, InventoryError};
use crate::text::clip;
use crate::traits::{Kind, Kinds, ValidateCtx};
use crate::{Object, js};
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

/// The words that the file and the code use for something else.
const RESERVED: [&str; 9] = [
    "secrets",
    "reviewers",
    "reviewer",
    "portforward",
    "portforwards",
    "targets",
    "kinds",
    "constructor",
    "fwd",
];
/// The kind column of the ports of the owner, which the log uses.
const PORT_LABEL: &str = "fwd";
const DEFINITION_KEYS: [&str; 6] = ["program", "args", "ping", "pingEvery", "label", "description"];

/// A text that lives as long as the process, one for each distinct text: the names of a kind are `&'static`, and those
/// of an own kind come from a file.
pub fn intern(text: &str) -> &'static str {
    static TEXTS: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut texts = TEXTS.lock().unwrap_or_else(PoisonError::into_inner);
    let texts = texts.get_or_insert_with(HashSet::new);
    if let Some(found) = texts.get(text) {
        return found;
    }
    let kept: &'static str = Box::leak(text.to_owned().into_boxed_str());
    texts.insert(kept);
    kept
}

/// `^[a-z][a-z0-9]{1,15}$`: the shape of the name of an own kind.
pub fn is_own_name_shape(name: &str) -> bool {
    let mut signs = name.bytes();
    signs.next().is_some_and(|first| first.is_ascii_lowercase())
        && (2..=16).contains(&name.len())
        && signs.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// `^[a-z][a-z0-9-]{0,3}$`: the shape of the label of an own kind.
pub fn is_own_label_shape(label: &str) -> bool {
    let mut signs = label.bytes();
    signs.next().is_some_and(|first| first.is_ascii_lowercase())
        && label.len() <= 4
        && signs.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

// The kinds of ksproxy among `kinds`, which may hold own ones already.
fn of_ksproxy_only(kinds: &Kinds) -> impl Iterator<Item = &dyn Kind> {
    kinds.iter().filter(|kind| kind.base_key() == kind.names().key)
}

fn of_ksproxy(kinds: &Kinds, name: &str) -> bool {
    of_ksproxy_only(kinds).any(|kind| {
        let names = kind.names();
        names.key == name || names.flag == Some(name) || names.label == name
    })
}

/// Whether a label is one of a kind of ksproxy, or of a port of the owner.
pub fn is_kind_label(kinds: &Kinds, label: &str) -> bool {
    label == PORT_LABEL || of_ksproxy_only(kinds).any(|kind| kind.names().label == label)
}

fn is_own_name(kinds: &Kinds, name: &str) -> bool {
    is_own_name_shape(name) && !RESERVED.contains(&name) && !of_ksproxy(kinds, name)
}

/// The label of an own kind without one: the first four signs of its name.
pub fn default_label(name: &str) -> String {
    name.chars().take(4).collect()
}

/// The name of the own kind that a tool name can belong to: NAME for NAME_exec.
pub fn own_name_of_tool<'a>(kinds: &Kinds, tool: &'a str) -> Option<&'a str> {
    tool.strip_suffix("_exec").filter(|name| is_own_name(kinds, name))
}

fn command_kind(kinds: &Kinds) -> Option<&dyn Kind> {
    kinds.by_key("command")
}

// The kinds of what a file says about them, `(name, written)`: the first of each name whose name, label and description
// can be used.
fn with_written<'a>(kinds: &Kinds, written: impl Iterator<Item = (&'a str, Option<&'a Object>)>) -> Kinds {
    let mut seen = BTreeSet::new();
    let mut own: Vec<Arc<dyn Kind>> = Vec::new();
    let empty = Object::new();
    for (name, one) in written {
        let one = one.unwrap_or(&empty);
        if !is_own_name(kinds, name) || seen.contains(name) {
            continue;
        }
        let label = match one.get("label") {
            None => default_label(name),
            Some(Value::String(label)) => label.clone(),
            Some(_) => continue,
        };
        let description = match one.get("description") {
            None => None,
            Some(Value::String(text)) => Some(text.as_str()),
            Some(_) => continue,
        };
        if !is_own_label_shape(&label) || is_kind_label(kinds, &label) {
            continue;
        }
        if let Some(kind) = command_kind(kinds).and_then(|c| c.own_kind(name, Some(&label), description, &empty)) {
            seen.insert(name);
            own.push(kind);
        }
    }
    kinds.with_own(&own)
}

/// `kindsOfSession`: the kinds of a session file, from its `kinds`. The file may have been changed: an entry that cannot
/// be used is left out, and a name of ksproxy never gets another meaning. These kinds are for names, texts and rules
/// only: they hold no program.
pub fn kinds_of_session(kinds: &Kinds, session: &Value) -> Kinds {
    let written = session.get("kinds").and_then(Value::as_array);
    let written = written.into_iter().flatten().filter_map(Value::as_object);
    let pairs = written.filter_map(|one| Some((one.get("name")?.as_str()?, Some(one))));
    with_written(kinds, pairs)
}

/// `rawKinds`: the kinds of a file that is not valid, for the web page.
pub fn raw_kinds(kinds: &Kinds, raw: &Value) -> Kinds {
    let written = raw.get("kinds").and_then(Value::as_object);
    let pairs = written.into_iter().flatten();
    with_written(kinds, pairs.map(|(name, one)| (name.as_str(), one.as_object())))
}

/// `sessionKinds`: the value of `kinds` in the session file, the own kinds that `selected`, a list of `{ kind, name }`,
/// names.
pub fn session_kinds(kinds: &Kinds, selected: &[Value]) -> Option<Value> {
    let named = |key: &str| {
        selected
            .iter()
            .any(|one| one.get("kind").and_then(Value::as_str) == Some(key))
    };
    let used: Vec<Value> = kinds
        .iter()
        .filter(|kind| kind.base_key() != kind.names().key && named(kind.names().key))
        .map(|kind| {
            let mut one = Object::new();
            one.insert("name".into(), kind.names().key.into());
            one.insert("label".into(), kind.names().label.into());
            if let Some(description) = kind.own_description() {
                one.insert("description".into(), description.into());
            }
            one.into()
        })
        .collect();
    (!used.is_empty()).then(|| used.into())
}

/// `checkedKind`: the kind of one entry of `kinds` of an inventory, checked: its name, its keys, its label, and its
/// program, args and ping as the command kind checks those of a target.
pub fn checked_kind(kinds: &Kinds, name: &str, definition: &Value) -> Checked<Arc<dyn Kind>> {
    let refused = |text: String| Err(InventoryError(text));
    let quoted = format!("inventory: kinds: {}", js::stringify(&clip(name, 64).into()));
    if RESERVED.contains(&name) {
        return refused(format!(
            "{quoted} is a word that ksproxy uses itself; choose another name"
        ));
    }
    if of_ksproxy(kinds, name) {
        return refused(format!("{quoted} is a kind of ksproxy itself; choose another name"));
    }
    if !is_own_name_shape(name) {
        return refused(format!(
            "{quoted}: name: must be 2 to 16 lower-case letters and digits, starting with a letter"
        ));
    }
    let place = format!("inventory: kinds: {name}");
    let Some(definition) = definition.as_object() else {
        return refused(format!("{place}: must be an object"));
    };
    checks::check_keys(definition, &DEFINITION_KEYS, &place)?;
    let label = match definition.get("label") {
        None => None,
        Some(Value::String(label)) if is_own_label_shape(label) => Some(label.as_str()),
        Some(_) => {
            return refused(format!(
                "{quoted}: label: must be 1 to 4 lower-case letters, digits and \"-\", starting with a letter"
            ));
        }
    };
    let shown = label.map_or_else(|| default_label(name), str::to_owned);
    if is_kind_label(kinds, &shown) {
        return refused(format!(
            "{quoted}: label: \"{shown}\" is the label of a kind of ksproxy itself; write another \"label\""
        ));
    }
    let description = match definition.get("description") {
        None => None,
        Some(Value::String(text)) => Some(text.as_str()),
        Some(_) => return refused(format!("{place}: description: must be a string")),
    };
    let Some(command) = command_kind(kinds) else {
        return refused(format!("{place}: there is no command kind"));
    };
    let mut entry = Object::new();
    entry.insert("name".into(), name.into());
    for key in ["program", "args", "ping", "pingEvery"] {
        if let Some(value) = definition.get(key) {
            entry.insert(key.into(), value.clone());
        }
    }
    entry.insert("allow".into(), Value::Array(Vec::new()));
    let reviewers = Object::new();
    let mut seen_ports = BTreeSet::new();
    let mut ctx = ValidateCtx {
        reviewers: &reviewers,
        seen_ports: &mut seen_ports,
    };
    command.validate(&entry, &place, &mut ctx)?;
    match command.own_kind(name, label, description, definition) {
        Some(kind) => Ok(kind),
        None => refused(format!("{place}: there is no command kind")),
    }
}
