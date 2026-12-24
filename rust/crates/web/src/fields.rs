//! src/web/fields.js: what the web page, and the box of a target on the full screen, show of a target.

use ksp_base::checks::DEFAULT_OUTPUT_KIB;
use ksp_base::mcp_names::describe_rule;
use ksp_base::{Object, js};
use ksp_inventory::portforward::FORWARD_KEY;
use serde_json::Value;

/// A target as `fields_of` reads it: the `item` of src/web/data.js, without what these two do not read.
#[derive(Clone)]
pub struct Item {
    /// The key of the kind.
    pub kind: String,
    /// The kind whose fields it has, for a target of an own kind: command.
    pub base: Option<String>,
    /// The validated target; None for an entry of a file that is not valid.
    pub target: Option<Object>,
    /// The entry as the file has it, when `target` is None.
    pub raw: Option<Object>,
    /// The name of the port forward that the target uses.
    pub forward: Option<String>,
}

/// One row of `fieldsOf`: a text, or `set`.
pub struct Field {
    pub name: String,
    pub value: String,
}

/// The rules of a target, each one whole as a line.
pub struct RuleLines {
    pub allow: Vec<String>,
    pub block: Vec<String>,
}

/// What is shown for a value that is there and not shown.
const SET: &str = "set";
/// The same in the JSON view.
pub(crate) const HIDDEN: &str = "[hidden]";
// The levels of the tree of the JSON view, and the most keys that it holds.
const JSON_DEPTH: usize = 4;
const JSON_KEYS: usize = 500;
// The row of the TLS mode of a target with a URL.
const TLS: &str = "tls";

// How a field of a list shows: the rows of the table, and the same value as the JSON view has it.
#[derive(Clone, Copy)]
enum Format {
    // A text, a number or a boolean as it is.
    Text,
    // Of a URL its scheme only, as the row `tls`; nothing of it in the JSON view.
    Scheme,
    // The variables of an mcp server: a plain value is never shown.
    ServerEnv,
    // The env of a command: a text shows.
    CommandEnv,
    // Of auth, the names of the variables that hold a credential: each key that ends in Env.
    Auth,
}

// The fields of every kind: the description, a limit, and the name of the portforward entry.
const EVERY: &[(&str, Format)] = &[
    ("description", Format::Text),
    ("maxOutputKiB", Format::Text),
    (FORWARD_KEY, Format::Text),
];

const SQL: &[(&str, Format)] = &[
    ("uriEnv", Format::Text),
    ("userEnv", Format::Text),
    ("passwordEnv", Format::Text),
    ("readOnly", Format::Text),
    ("tls", Format::Text),
];

// The fields of cassandra, mssql and oracle.
const CHECKED_SQL: &[(&str, Format)] = &[
    ("userEnv", Format::Text),
    ("passwordEnv", Format::Text),
    ("readOnly", Format::Text),
    ("tls", Format::Text),
];

// The fields of each kind, by the names of the validated target. `url` of elasticsearch and rabbitmq is what an entry of
// a file that is not valid has; validate makes it baseUrl.
fn kind_formats(kind: &str) -> &'static [(&'static str, Format)] {
    match kind {
        "http" => &[("baseUrl", Format::Scheme), ("auth", Format::Auth)],
        "command" => &[
            ("env", Format::CommandEnv),
            ("ping", Format::Text),
            ("pingEvery", Format::Text),
        ],
        "elasticsearch" | "rabbitmq" => &[
            ("baseUrl", Format::Scheme),
            ("url", Format::Scheme),
            ("auth", Format::Auth),
        ],
        "redis" => &[
            ("tls", Format::Text),
            ("uriEnv", Format::Text),
            ("userEnv", Format::Text),
            ("passwordEnv", Format::Text),
        ],
        "postgres" | "mysql" => SQL,
        "cassandra" | "mssql" | "oracle" => CHECKED_SQL,
        "sqlite" => &[("readOnly", Format::Text)],
        "mongodb" => &[("uriEnv", Format::Text), ("writes", Format::Text)],
        "kafka" => &[("writes", Format::Text)],
        "mcp" => &[
            ("url", Format::Scheme),
            ("env", Format::ServerEnv),
            ("tokenEnv", Format::Text),
            ("userEnv", Format::Text),
            ("timeoutSeconds", Format::Text),
            ("pingTimeoutSeconds", Format::Text),
        ],
        _ => &[],
    }
}

fn format_of(kind: &str, name: &str) -> Option<Format> {
    let all = EVERY.iter().chain(kind_formats(kind));
    all.filter(|(known, _)| *known == name)
        .map(|(_, format)| *format)
        .next()
}

// The credential variables that an entry of elasticsearch or rabbitmq writes at its top level: the JSON view shows their
// names, as the table shows them inside auth.
fn written_format(kind: &str, name: &str) -> Option<Format> {
    let written =
        matches!(kind, "elasticsearch" | "rabbitmq") && matches!(name, "apiKeyEnv" | "userEnv" | "passwordEnv");
    written.then_some(Format::Text).or_else(|| format_of(kind, name))
}

// A text, a number or a boolean, as `String` writes it.
fn text_of(value: &Value) -> Option<String> {
    matches!(value, Value::String(_) | Value::Number(_) | Value::Bool(_)).then(|| js::to_text(value))
}

fn text_or_hidden(value: &Value) -> Value {
    if text_of(value).is_some() {
        value.clone()
    } else {
        HIDDEN.into()
    }
}

// Whether a value is {"fromEnv": NAME}.
fn is_from_env(value: &Value) -> bool {
    value.get("fromEnv").and_then(text_of).is_some()
}

fn row(name: &str, value: Option<String>) -> Field {
    Field {
        name: name.into(),
        value: value.unwrap_or_else(|| SET.into()),
    }
}

fn scheme(value: &Value) -> Option<String> {
    let protocol = js::url::parse(&js::try_to_text(value)?)?.protocol();
    match protocol.as_str() {
        "https:" => Some("https".into()),
        "http:" => Some("http".into()),
        _ => None,
    }
}

fn rows_of(format: Format, name: &str, value: &Value, out: &mut Vec<Field>) {
    match format {
        Format::Text => out.push(row(name, text_of(value))),
        Format::Scheme => out.push(row(TLS, scheme(value))),
        Format::ServerEnv | Format::CommandEnv | Format::Auth => {
            let Some(parts) = value.as_object() else {
                out.push(row(name, None));
                return;
            };
            for (key, part) in parts.iter().filter(|(_, part)| !is_default(part, None)) {
                let at = format!("{name}.{key}");
                match format {
                    Format::ServerEnv => {
                        let from = part.get("fromEnv").filter(|_| is_from_env(part));
                        out.push(row(&at, from.map(js::to_text)));
                    }
                    Format::CommandEnv => rows_of(Format::Text, &at, part, out),
                    _ if key.ends_with("Env") => rows_of(Format::Text, &at, part, out),
                    _ => {}
                }
            }
        }
    }
}

// The first keys of an object that the tree may still hold; `room` loses their number.
fn take_keys<'a>(value: &'a Object, room: &mut usize) -> Vec<(&'a String, &'a Value)> {
    let taken: Vec<_> = value.iter().take(*room).collect();
    *room -= taken.len();
    taken
}

// The tree of an object, each of the keys that the tree may hold with what `one` makes of it.
fn tree(value: &Object, room: &mut usize, mut one: impl FnMut(&str, &Value, &mut usize) -> Value) -> Value {
    let taken = take_keys(value, room);
    let entries = taken.into_iter().map(|(key, item)| (key.clone(), one(key, item, room)));
    Value::Object(entries.collect())
}

// A value that nothing of it shows: an object keeps its keys, down to JSON_DEPTH levels; anything else is one HIDDEN, so
// that no length shows.
fn hide(value: &Value, room: &mut usize, depth: usize) -> Value {
    match value.as_object() {
        Some(object) if depth < JSON_DEPTH => tree(object, room, |_, item, room| hide(item, room, depth + 1)),
        _ => HIDDEN.into(),
    }
}

// Whether a value is a source object: {"from": "secret", "key": ...} and the like.
fn is_source(value: &Value) -> bool {
    let from = value.get("from").and_then(Value::as_str);
    from.is_some_and(|from| ["secret", "env", "file", "bash"].contains(&from))
}

// /^[A-Z_][A-Z0-9_]{0,63}$/ of what `test` makes of the key.
fn is_variable(value: &Value) -> bool {
    let Some(name) = js::try_to_text(value) else {
        return false;
    };
    let lead = name.bytes().next().is_some_and(|b| b.is_ascii_uppercase() || b == b'_');
    lead && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

// A source object as written: from, and the name of a secret or a variable; the path of a file and the args of bash are
// hidden. In another object, such as credentials and its headers, each key stays and each text is hidden.
fn sources(value: &Value, room: &mut usize, depth: usize) -> Value {
    let Some(object) = value.as_object().filter(|_| depth < JSON_DEPTH) else {
        return HIDDEN.into();
    };
    if !is_source(value) {
        return tree(object, room, |_, item, room| sources(item, room, depth + 1));
    }
    let from = value.get("from").and_then(Value::as_str);
    let named = matches!(from, Some("secret" | "env")) && value.get("key").is_some_and(is_variable);
    tree(object, room, |key, item, _| {
        if key == "from" || (key == "key" && named) {
            item.clone()
        } else {
            HIDDEN.into()
        }
    })
}

// A variable that is {"fromEnv": NAME}, as written: its name shows, and no other key of it.
fn from_env(value: &Value, room: &mut usize, depth: usize) -> Value {
    let Some(object) = value.as_object() else {
        return HIDDEN.into();
    };
    tree(object, room, |key, item, room| {
        if key == "fromEnv" {
            item.clone()
        } else {
            hide(item, room, depth + 1)
        }
    })
}

// The value as the entry has it written, where the table shows it.
fn json_value(format: Format, value: &Value, room: &mut usize, depth: usize) -> Value {
    match format {
        Format::Text => text_or_hidden(value),
        Format::Scheme => HIDDEN.into(),
        Format::ServerEnv | Format::CommandEnv | Format::Auth => {
            let Some(parts) = value.as_object().filter(|_| depth < JSON_DEPTH) else {
                return HIDDEN.into();
            };
            tree(parts, room, |key, part, room| {
                let depth = depth + 1;
                match format {
                    Format::Auth if key.ends_with("Env") => text_or_hidden(part),
                    Format::Auth => hide(part, room, depth),
                    _ if is_from_env(part) => from_env(part, room, depth),
                    _ if is_source(part) => sources(part, room, depth),
                    Format::CommandEnv => text_or_hidden(part),
                    _ => HIDDEN.into(),
                }
            })
        }
    }
}

// The default that validate gives a field of a kind, beyond none, an empty text and an empty object.
fn default_of(kind: &str, name: &str, target: &Object) -> Option<Value> {
    Some(match (kind, name) {
        (_, "maxOutputKiB") => DEFAULT_OUTPUT_KIB.into(),
        ("command", "pingEvery") => 30.into(),
        ("redis", "tls") => false.into(),
        ("postgres" | "mysql" | "sqlite" | "cassandra" | "mssql" | "oracle", "readOnly") => true.into(),
        ("postgres" | "mysql", "tls") => if target.get("caFile") == Some(&Value::Null) {
            "prefer"
        } else {
            "verify"
        }
        .into(),
        ("cassandra" | "mssql" | "oracle", "tls") => if target.get("caFile") == Some(&Value::Null) {
            "off"
        } else {
            "verify"
        }
        .into(),
        ("mongodb" | "kafka", "writes") => false.into(),
        ("mcp", "timeoutSeconds") => 60.into(),
        _ => return None,
    })
}

// Whether a value is the default of its field: none, an empty text or object, or the default given.
fn is_default(value: &Value, given: Option<Value>) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) if text.is_empty() => true,
        Value::Object(object) if object.is_empty() => true,
        _ => given.is_some_and(|given| js::stringify(value) == js::stringify(&given)),
    }
}

// Whether the entry itself names tls beside uriEnv: then a default value is shown too, since the entry asks for less
// than the string may ask for. The validated target knows it as tlsNamed, which is read here and never copied.
fn names_tls_beside_string(name: &str, target: &Object) -> bool {
    name == TLS && target.contains_key("uriEnv") && target.get("tlsNamed") == Some(&Value::Bool(true))
}

// The kind whose fields a target has (`baseOfItem`).
fn base_of(item: &Item) -> &str {
    item.base.as_deref().unwrap_or(&item.kind)
}

/// `fieldsOf`: the fields of the lists that a target has, in its order, then its portforward. An entry of a file that is
/// not valid gives each field of the lists that it has as `set`.
pub fn fields_of(item: &Item) -> Vec<Field> {
    let Some(target) = &item.target else {
        let names = item.raw.iter().flat_map(Object::keys);
        let shown = names.filter_map(|name| Some((name, format_of(base_of(item), name)?)));
        return shown
            .map(|(name, format)| row(if matches!(format, Format::Scheme) { TLS } else { name }, None))
            .collect();
    };
    let mut entries: Object = target.clone();
    if let Some(forward) = &item.forward {
        entries.insert(FORWARD_KEY.into(), forward.clone().into());
    } else if entries.contains_key(FORWARD_KEY) {
        entries.insert(FORWARD_KEY.into(), Value::Null);
    }
    let mut out = Vec::new();
    for (name, value) in &entries {
        let Some(format) = format_of(base_of(item), name) else {
            continue;
        };
        if names_tls_beside_string(name, target) || !is_default(value, default_of(base_of(item), name, target)) {
            rows_of(format, name, value, &mut out);
        }
    }
    out
}

// A list of rules, each one whole as a line.
fn lines_of(rules: Option<&Value>) -> Vec<String> {
    let rules = rules.and_then(Value::as_array).into_iter().flatten();
    rules.map(describe_rule).collect()
}

/// `rulesOf`: allow "any" is the line `any`. None for an entry of a file that is not valid.
pub fn rules_of(item: &Item) -> Option<RuleLines> {
    let target = item.target.as_ref()?;
    let allow = target.get("allow");
    Some(RuleLines {
        allow: if allow.is_some_and(|allow| allow == "any") {
            vec!["any".into()]
        } else {
            lines_of(allow)
        },
        block: lines_of(target.get("block")),
    })
}

/// `jsonOf`: the entry of a target as the JSON view shows it, a tree with each key of the entry as it is written, name
/// first. `written` is the entry as the file has it; without it the entry of a file that is not valid, or the validated
/// target stands in. Null when there is none of them.
pub(crate) fn json_of(item: &Item, written: Option<&Value>) -> Value {
    let entry = match written {
        Some(Value::Object(written)) => Some(written),
        Some(_) => item.target.as_ref(),
        None => item.raw.as_ref().or(item.target.as_ref()),
    };
    let Some(entry) = entry else {
        return Value::Null;
    };
    let rules = rules_of(item);
    let mut room = JSON_KEYS;
    let mut keys: Vec<&String> = take_keys(entry, &mut room).into_iter().map(|(key, _)| key).collect();
    if let Some((name, _)) = entry.get_key_value("name") {
        keys.retain(|key| *key != "name");
        keys.insert(0, name);
    }
    let shown = |key: &str, value: &Value, room: &mut usize| match (key, &item.target, &rules) {
        ("name", ..) if value.is_string() => value.clone(),
        ("name", ..) => HIDDEN.into(),
        ("allow", Some(target), _) if target.get("allow").is_some_and(|allow| allow == "any") => "any".into(),
        ("allow", _, Some(rules)) => rules.allow.clone().into(),
        ("block", _, Some(rules)) => rules.block.clone().into(),
        ("credentials", Some(_), _) => sources(value, room, 1),
        (_, Some(_), _) => match written_format(base_of(item), key) {
            Some(format) => json_value(format, value, room, 1),
            None => hide(value, room, 1),
        },
        _ => hide(value, room, 1),
    };
    let mut tree = Object::new();
    for key in keys {
        if let Some(value) = entry.get(key) {
            tree.insert(key.clone(), shown(key, value, &mut room));
        }
    }
    Value::Object(tree)
}

#[cfg(test)]
#[path = "fields_tests.rs"]
mod tests;
