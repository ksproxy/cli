//! src/kinds/mcp/export.js: what an mcp target gives the list of tools of the agent, and the file mcp-tools.json.
//!
//! Only a tool that a rule names is exported, and only when its definition is safe for the API of the agent. Every
//! secret value of the target is hidden in every text and number of the schema, before it is cleaned or clipped.

use crate::client::shown_text;
use crate::rules::{blocks_tool, entries, rule_tool};
use ksp_base::http::hide::hide_secrets;
pub use ksp_base::mcp_names::{MAX_NAME, SESSION_BUDGET, TOOLS_FILE};
use ksp_base::shared::{MAX_JSON_DEPTH, too_deep};
use ksp_base::{Object, js};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

pub const MAX_EXPORTED: usize = 200;
pub const MAX_SCHEMA_BYTES: usize = 64 * 1024;
pub const MAX_DESCRIPTION: usize = 1000;
const TOP_COMBINERS: [&str; 3] = ["oneOf", "anyOf", "allOf"];
const TEXT_KEYS: [&str; 2] = ["description", "title"];
const VALUE_KEYS: [&str; 4] = ["default", "enum", "const", "examples"];
const NAME_KEYS: [&str; 6] = [
    "properties",
    "patternProperties",
    "$defs",
    "definitions",
    "dependentSchemas",
    "dependencies",
];
const HIDDEN_REASON: &str = "its input schema holds a hidden character (a control, format or variation selector character) in a key or in a value other than a description or a title";
/// The fewest characters of the JSON text of a secret number that hides a number by its value.
const SHORT_NUMBER: usize = 8;

/// The hidden characters, the one set both for cleaning and for refusing: control characters but the newline and the
/// tab, format characters, the line and paragraph separators and the variation selectors (Unicode of Node 24).
fn is_hidden(c: char) -> bool {
    matches!(c,
        '\0'..='\u{8}' | '\u{b}'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}'
        | '\u{70f}' | '\u{890}'..='\u{891}' | '\u{8e2}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
        | '\u{110bd}' | '\u{110cd}' | '\u{13430}'..='\u{1343f}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
        | '\u{e0001}' | '\u{e0020}'..='\u{e007f}' | '\u{e0100}'..='\u{e01ef}'
    )
}

fn cleaned(text: &str) -> String {
    text.replace('\t', " ").replace(is_hidden, "")
}

/// A text of the server as the agent may see it: every secret hidden, the hidden characters removed, and every secret
/// hidden again, as removing a character can join the pieces of one.
pub fn clean_text(text: &str, hidden: &[String]) -> String {
    hide_secrets(&cleaned(&hide_secrets(text, hidden, false)), hidden, true)
}

/// Whether a schema holds a hidden character in a key, or in a text that is not the value of a description or a title.
/// U+FFFD counts as one: half a surrogate pair of the server's line is read as it, and Node holds that half for hidden.
/// It keeps its own stack.
fn schema_hides_text(schema: &Value) -> bool {
    let hidden = |text: &str| text.contains(|c| is_hidden(c) || c == '\u{fffd}');
    let mut stack = vec![(schema, false)];
    while let Some((item, is_text)) = stack.pop() {
        match item {
            Value::String(text) if !is_text && hidden(text) => return true,
            Value::Array(items) => stack.extend(items.iter().map(|child| (child, false))),
            Value::Object(object) => {
                for (key, child) in object {
                    if hidden(key) {
                        return true;
                    }
                    stack.push((child, TEXT_KEYS.contains(&key.as_str())));
                }
            }
            _ => {}
        }
    }
    false
}

/// Where a value of a schema is: an object whose keys are keywords, one whose keys are names, or data.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Keywords,
    Names,
    Values,
}

fn place_of(key: &str, place: Place) -> Place {
    if place == Place::Values || (place == Place::Keywords && VALUE_KEYS.contains(&key)) {
        return Place::Values;
    }
    if place == Place::Keywords && (NAME_KEYS.contains(&key) || key == "dependencies") {
        Place::Names
    } else {
        Place::Keywords
    }
}

/// The texts to hide, and the numbers that those written as decimal numbers are.
struct Secrets<'a> {
    hidden: &'a [String],
    numbers: Vec<f64>,
}

/// `^[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?$`.
fn is_decimal(text: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let unsigned = |text: &'_ str| {
        text.strip_prefix(['+', '-'])
            .map_or_else(|| text.to_owned(), str::to_owned)
    };
    let text = unsigned(text);
    let (mantissa, exponent) = match text.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(unsigned(exponent))),
        None => (text.as_str(), None),
    };
    let fits = match mantissa.split_once('.') {
        Some(("", fraction)) => digits(fraction),
        Some((whole, fraction)) => digits(whole) && (fraction.is_empty() || digits(fraction)),
        None => digits(mantissa),
    };
    fits && exponent.is_none_or(|exponent| digits(&exponent))
}

fn secret_numbers(hidden: &[String]) -> Vec<f64> {
    let numbers = hidden
        .iter()
        .filter(|text| is_decimal(text))
        .filter_map(|text| text.parse::<f64>().ok());
    numbers
        .filter(|value| value.is_finite() && js::number_text(*value).len() >= SHORT_NUMBER)
        .collect()
}

/// A number as the agent may see it; None where the schema needs a number and this one must not be shown.
fn hidden_number(value: &Value, secrets: &Secrets<'_>, place: Place) -> Option<Value> {
    let text = js::stringify(value);
    let shown = if value.as_f64().is_some_and(|number| secrets.numbers.contains(&number)) {
        hide_secrets(&text, &[text.as_str()], true)
    } else {
        hide_secrets(&text, secrets.hidden, true)
    };
    if shown == text {
        return Some(value.clone());
    }
    (place == Place::Values).then(|| shown.into())
}

/// A copy of a schema value with every key, text and number hidden, and description and title texts cleaned; None for a
/// number that is left out. The schema is at most `MAX_JSON_DEPTH` deep here.
fn copy_schema(value: &Value, secrets: &Secrets<'_>, place: Place) -> Option<Value> {
    Some(match value {
        Value::Array(items) => items
            .iter()
            .filter_map(|item| copy_schema(item, secrets, place))
            .collect::<Vec<_>>()
            .into(),
        Value::Object(object) => {
            let mut out = Map::new();
            for (key, item) in object {
                let copied = match item {
                    Value::String(text) if TEXT_KEYS.contains(&key.as_str()) => {
                        Some(clean_text(text, secrets.hidden).into())
                    }
                    _ => copy_schema(item, secrets, place_of(key, place)),
                };
                if let Some(copied) = copied {
                    out.insert(hide_secrets(key, secrets.hidden, true), copied);
                }
            }
            js::object_order(out).into()
        }
        Value::Number(_) => return hidden_number(value, secrets, place),
        Value::String(text) => hide_secrets(text, secrets.hidden, true).into(),
        other => other.clone(),
    })
}

/// The schema the agent sees: the pinned arguments out of properties and required.
fn agent_schema(schema: &Object, pinned: &[String]) -> Value {
    let mut out = schema.clone();
    if let Some(Value::Object(properties)) = out.get_mut("properties") {
        properties.retain(|name, _| !pinned.contains(name));
    }
    if let Some(Value::Array(required)) = out.get_mut("required") {
        required.retain(|name| !name.as_str().is_some_and(|name| pinned.iter().any(|p| p == name)));
    }
    out.into()
}

/// The definition of one listed tool for the agent, or why it is not exported.
fn definition_of(target: &Object, name: &str, tool: &Value, hidden: &[String]) -> Result<Value, String> {
    let server = target.get("name").map_or_else(|| "undefined".to_owned(), js::to_text);
    let full = format!("{server}__{name}");
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)) {
        return Err("its name holds characters other than letters, digits, _ and -".to_owned());
    }
    if js::len(&full) > MAX_NAME {
        return Err(format!("{full} is longer than {MAX_NAME} characters"));
    }
    let typed = |schema: &&Object| schema.get("type").is_some_and(|kind| kind == "object");
    let Some(schema) = tool.get("inputSchema").and_then(Value::as_object).filter(typed) else {
        return Err("its input schema does not have type \"object\" at the top".to_owned());
    };
    if TOP_COMBINERS.iter().any(|key| schema.contains_key(*key)) {
        return Err("its input schema has oneOf, anyOf or allOf at the top".to_owned());
    }
    let whole = Value::Object(schema.clone());
    if too_deep(&whole, MAX_JSON_DEPTH) {
        return Err(format!(
            "its input schema is nested more than {MAX_JSON_DEPTH} levels deep"
        ));
    }
    if schema_hides_text(&whole) {
        return Err(HIDDEN_REASON.to_owned());
    }
    let pinned = target.get("arguments").and_then(Value::as_object);
    let pinned: Vec<String> = pinned.into_iter().flat_map(|pinned| pinned.keys().cloned()).collect();
    let secrets = Secrets {
        hidden,
        numbers: secret_numbers(hidden),
    };
    let input_schema = copy_schema(&agent_schema(schema, &pinned), &secrets, Place::Keywords).unwrap_or_default();
    if js::stringify(&input_schema).len() > MAX_SCHEMA_BYTES {
        return Err(format!(
            "its input schema is larger than {} KiB",
            MAX_SCHEMA_BYTES / 1024
        ));
    }
    let description = tool.get("description").and_then(Value::as_str).unwrap_or_default();
    let description = shown_text(description, hidden, MAX_DESCRIPTION, cleaned);
    Ok(json!({
        "name": full,
        "description": js::trim_end(&format!("[from the MCP server \"{server}\"] {description}")),
        "inputSchema": input_schema,
    }))
}

/// One name of the list of a server.
pub enum Listed {
    Duplicate,
    /// `properties`: the names of the top-level properties of its schema, or None when it has none.
    Tool {
        tool: Value,
        properties: Option<Vec<String>>,
    },
}

/// The listed tools by name, in the order the server first names them.
#[derive(Default)]
pub struct Index {
    listed: Vec<(String, Listed)>,
    places: HashMap<String, usize>,
}

impl Index {
    pub fn get(&self, name: &str) -> Option<&Listed> {
        self.places
            .get(name)
            .and_then(|at| self.listed.get(*at))
            .map(|(_, listed)| listed)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Listed)> {
        self.listed.iter().map(|(name, listed)| (name.as_str(), listed))
    }
}

/// The index of a list of tools: a tool listed twice is `Duplicate`; an entry without a text name is left out.
pub fn index_tools(tools: &[Value]) -> Index {
    let mut index = Index::default();
    for tool in tools {
        let Some(name) = tool.get("name").and_then(Value::as_str) else {
            continue;
        };
        if let Some(at) = index.places.get(name) {
            if let Some(entry) = index.listed.get_mut(*at) {
                entry.1 = Listed::Duplicate;
            }
            continue;
        }
        let properties = tool
            .get("inputSchema")
            .and_then(|schema| schema.get("properties"))
            .and_then(Value::as_object);
        let properties = properties.map(|properties| properties.keys().cloned().collect());
        index.places.insert(name.to_owned(), index.listed.len());
        index.listed.push((
            name.to_owned(),
            Listed::Tool {
                tool: tool.clone(),
                properties,
            },
        ));
    }
    index
}

/// The arguments that a rule names and the tool does not declare.
fn undeclared(rule: &Value, properties: &[String]) -> Result<Vec<String>, String> {
    let named = match rule {
        Value::String(_) => Vec::new(),
        _ => entries(rule.get("arguments"))?,
    };
    let named = named.into_iter().map(|(name, _)| name.into_owned());
    Ok(named.filter(|name| !properties.contains(name)).collect())
}

fn name_of(rule: &Value) -> Result<String, String> {
    Ok(rule_tool(rule)?.map_or_else(|| "undefined".to_owned(), js::to_text))
}

/// The notes of the block rules: a tool the server does not list in any letter case, an argument the tool does not
/// declare.
fn block_notes(block: &[Value], by_name: &Index) -> Result<Vec<String>, String> {
    let names: HashSet<String> = by_name.iter().map(|(name, _)| js::lower(name)).collect();
    let mut notes = Vec::new();
    for (i, rule) in block.iter().enumerate() {
        let name = name_of(rule)?;
        if !names.contains(&js::lower(&name)) {
            notes.push(format!("block[{i}]: the MCP server does not list the tool {name}"));
        } else if let Some(Listed::Tool {
            properties: Some(properties),
            ..
        }) = by_name.get(&name)
        {
            for argument in undeclared(rule, properties)? {
                notes.push(format!("block[{i}]: the tool {name} declares no argument {argument}"));
            }
        }
    }
    Ok(notes)
}

/// One tool that the agent gets.
#[derive(Debug, Clone, PartialEq)]
pub struct Exported {
    pub tool: String,
    pub definition: Value,
}

#[derive(Debug, Default)]
pub struct Export {
    pub exported: Vec<Exported>,
    pub notes: Vec<String>,
}

/// What a target exports, from its rules and the tools its server listed, in the order the rules first name them.
pub fn export_tools(target: &Object, by_name: &Index, hidden: &[String]) -> Result<Export, String> {
    let list = |key: &str| target.get(key).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let (mut notes, mut exported) = (Vec::new(), Vec::new());
    let mut seen = HashSet::new();
    let block = target.get("block");
    let mut over = 0;
    for (i, rule) in list("allow").iter().enumerate() {
        let name = name_of(rule)?;
        if blocks_tool(block, &name)? {
            continue;
        }
        let Some(listed) = by_name.get(&name) else {
            notes.push(format!("allow[{i}]: the MCP server does not list the tool {name}"));
            continue;
        };
        if let Listed::Tool {
            properties: Some(properties),
            ..
        } = listed
        {
            for argument in undeclared(rule, properties)? {
                notes.push(format!("allow[{i}]: the tool {name} declares no argument {argument}"));
            }
        }
        if !seen.insert(name.clone()) {
            continue;
        }
        let Listed::Tool { tool, .. } = listed else {
            notes.push(format!(
                "tool {name} is not exported: the MCP server lists it more than once"
            ));
            continue;
        };
        match definition_of(target, &name, tool, hidden) {
            Err(reason) => notes.push(format!("tool {name} is not exported: {reason}")),
            Ok(_) if exported.len() == MAX_EXPORTED => over += 1,
            Ok(definition) => exported.push(Exported { tool: name, definition }),
        }
    }
    if over > 0 {
        notes.push(format!(
            "{over} more tools that the rules name are not exported: a target exports at most {MAX_EXPORTED}"
        ));
    }
    notes.extend(block_notes(list("block"), by_name)?);
    Ok(Export { exported, notes })
}

/// One opened target, as the list of tools reads it.
pub struct ToolsEntry<'a> {
    pub name: &'a str,
    pub timeout_seconds: &'a Value,
    pub exported: &'a [Exported],
    /// The tools it has; only read for an entry that keeps its list.
    pub tool_names: &'a [String],
}

/// The tools that fit, each with the index of its entry, and the number each entry lost.
pub type Fitted<'a> = (Vec<(usize, &'a Exported)>, Vec<(usize, usize)>);

/// The tools of the opened targets that the agent gets, in list order, within `SESSION_BUDGET` bytes of definitions.
/// An entry for which `keeps` is true is never cut; its bytes are counted first.
pub fn fit_tools<'a>(entries: &[ToolsEntry<'a>], keeps: &dyn Fn(usize) -> bool) -> Fitted<'a> {
    let list = |i: usize, entry: &ToolsEntry<'a>| -> Vec<&'a Exported> {
        let has: Option<HashSet<&str>> = keeps(i).then(|| entry.tool_names.iter().map(String::as_str).collect());
        entry
            .exported
            .iter()
            .filter(|item| has.as_ref().is_none_or(|has| has.contains(item.tool.as_str())))
            .collect()
    };
    let bytes = |item: &Exported| js::stringify(&item.definition).len();
    let kept_entries = entries.iter().enumerate().filter(|(i, _)| keeps(*i));
    let mut used: usize = kept_entries.flat_map(|(i, entry)| list(i, entry)).map(bytes).sum();
    let (mut given, mut cuts, mut full) = (Vec::new(), Vec::new(), false);
    for (i, entry) in entries.iter().enumerate() {
        let list = list(i, entry);
        let mut kept = 0;
        for item in &list {
            if !keeps(i) {
                used += bytes(item);
                if full || used > SESSION_BUDGET {
                    full = true;
                    break;
                }
            }
            given.push((i, *item));
            kept += 1;
        }
        if kept < list.len() {
            cuts.push((i, list.len() - kept));
        }
    }
    (given, cuts)
}

/// The text of mcp-tools.json for the opened targets and what each lost, or None when no target is open.
pub fn tools_file_text(
    entries: &[ToolsEntry<'_>],
    pid: &Value,
    process_started_at: &Value,
    keeps: &dyn Fn(usize) -> bool,
) -> Option<(String, Vec<(usize, usize)>)> {
    if entries.is_empty() {
        return None;
    }
    let (given, cuts) = fit_tools(entries, keeps);
    let tools: Vec<Value> = given
        .iter()
        .filter_map(|(i, item)| {
            let entry = entries.get(*i)?;
            Some(json!({
                "target": entry.name, "tool": item.tool, "timeoutSeconds": entry.timeout_seconds, "definition": item.definition,
            }))
        })
        .collect();
    let file = json!({ "version": 1, "pid": pid, "processStartedAt": process_started_at, "tools": tools });
    Some((format!("{}\n", js::stringify(&file)), cuts))
}

#[cfg(test)]
mod tests;
