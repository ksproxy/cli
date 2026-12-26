//! src/start-screen/boxes.js: the text of the boxes of the screen: the box of a row of the log, the box of a target and
//! the box of the key ?. Every text is cleaned here. A box shows never the answer of a call, never a connection and never
//! a secret.

use ksp_base::audit::{FieldOptions, Fields, RuleText, log_fields, rule_shown};
use ksp_base::text::sanitize_for_terminal;
use ksp_base::traits::Kinds;
use ksp_base::{Object, js};
use ksp_web::fields::{Field, Item, fields_of, rules_of};
use ksp_wire::log_format::id_of;
use serde_json::Value;

use crate::state::{Row, Target};

/// The title and the lines of a box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    pub title: String,
    pub lines: Vec<String>,
}

fn clean(text: &str) -> String {
    sanitize_for_terminal(text)
}

// The events of a line that says UP or DOWN: start ends it after that word without -v, so the box says the rest.
const STATE_EVENTS: [&str; 3] = ["target_up", "target_recovered", "target_down"];

// The lines of a row that is no call: its whole text, and for a row of an UP or DOWN line the reason, the text that -v
// prints behind the word, when the row does not end with it.
fn text_lines(row: &Row, fields: Option<&Fields>) -> Vec<String> {
    let text = js::trim(&clean(&row.text)).to_owned();
    let event = row.entry.as_ref().and_then(|entry| entry.get("event"));
    let stated = event
        .and_then(Value::as_str)
        .is_some_and(|event| STATE_EVENTS.contains(&event));
    // A row of start -v ends with the reason, unless it was cut.
    let reason = fields
        .filter(|fields| stated && !text.ends_with(js::trim(&clean(&fields.command))))
        .map(|fields| &*fields.command);
    let mut lines = vec![text];
    field(&mut lines, "reason", reason.unwrap_or_default());
    lines
}

// "name: value", empty values left out.
fn field(lines: &mut Vec<String>, name: &str, value: &str) {
    if !value.is_empty() {
        lines.push(format!("{name}: {}", clean(value)));
    }
}

fn bytes(entry: &Object, key: &str) -> Option<String> {
    let value = entry
        .get(key)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())?;
    Some(format!("{}B", js::number_text(value)))
}

// The status of a call: its word, its exit code when the word does not say it, and its duration.
fn status_line(entry: &Object, fields: &Fields) -> String {
    let started = entry.get("event").is_some_and(|event| event == "call_start");
    let code = entry.get("exitCode").filter(|code| !code.is_null());
    let exit = code
        .filter(|_| !started && !fields.status.starts_with("exit "))
        .map(|code| format!("exit {}", clean(&js::to_text(code))));
    let parts = [Some(fields.status.clone()), exit, Some(fields.duration.clone())];
    let shown: Vec<String> = parts.into_iter().flatten().filter(|part| !part.is_empty()).collect();
    shown.join(", ")
}

fn call_lines(entry: &Object, fields: &Fields, kinds: &Kinds, rule_text: Option<&RuleText>) -> Vec<String> {
    let mut lines = Vec::new();
    field(&mut lines, "status", &status_line(entry, fields));
    field(&mut lines, "command", &fields.command);
    field(
        &mut lines,
        "rule",
        &rule_shown(kinds, entry, rule_text).unwrap_or_default(),
    );
    // An object or a list is a review, any other value is none.
    if let Some(review) = entry
        .get("review")
        .filter(|review| review.is_object() || review.is_array())
    {
        let reason = review.get("reason").filter(|reason| !reason.is_null());
        let reason = reason.map_or_else(|| "model approved".to_owned(), js::to_text);
        field(&mut lines, "review", &clean(&reason));
    }
    if entry.get("decision").is_some_and(|decision| decision == "refused") {
        let reason = entry.get("reason").filter(|reason| !reason.is_null());
        field(&mut lines, "reason", &reason.map(js::to_text).unwrap_or_default());
    }
    let sizes = [("stdoutBytes", "out"), ("stderrBytes", "err")];
    let sizes: Vec<String> = sizes
        .iter()
        .filter_map(|(key, word)| Some(format!("{word} {}", bytes(entry, key)?)))
        .collect();
    field(&mut lines, "size", &sizes.join(", "));
    lines
}

/// The box of a row: its id, time, kind and name as the title; for a call its status (word, exit code, duration),
/// command, rule, review reason, refusal reason and sizes; for any other row its whole text, and for a row of an UP or
/// DOWN line the reason when the row does not end with it. A STARTED row shows what it has so far. `several`: the run has
/// several projects.
pub fn row_box(row: &Row, kinds: &Kinds, several: bool, rule_text: Option<&RuleText>) -> Content {
    let fields = row.entry.as_ref().or(row.said.as_ref()).and_then(|source| {
        let options = FieldOptions {
            project: row.project.as_deref(),
            several,
            plain: true,
            said: row.entry.is_none(),
            rule_text,
            ..FieldOptions::default()
        };
        log_fields(kinds, source, options)
    });
    let title = fields.as_ref().map_or_else(
        || "row".to_owned(),
        |fields| {
            let id = id_of(row.entry.as_ref());
            // An earlier row of the key h says its date, as its line does.
            let when = if row.earlier {
                format!("{} {}", fields.date, fields.time)
            } else {
                fields.time.clone()
            };
            let title = format!("{id}  {when}  {}  {}", fields.kind, fields.name);
            js::trim(&title).to_owned()
        },
    );
    let call = row.entry.as_ref().filter(|entry| {
        let event = entry.get("event");
        event.is_none_or(|event| event == "call" || event == "call_start")
    });
    let lines = match (call, &fields) {
        (Some(entry), Some(fields)) => call_lines(entry, fields, kinds, rule_text),
        _ => text_lines(row, fields.as_ref()),
    };
    Content { title, lines }
}

/// The box of a target of the table: its status and the reason of it, the description, what it allows, the fields that
/// the web page shows for it, and its allow and block rules as texts. `item` is None for a target that is not known any
/// more.
pub fn target_box(target: &Target, item: Option<&Item>) -> Content {
    let mut lines = Vec::new();
    field(&mut lines, "status", target.status.unwrap_or("not opened"));
    field(&mut lines, "reason", &target.reason);
    field(&mut lines, "description", &target.description);
    field(&mut lines, "allowed", &target.count);
    if let Some(item) = item {
        let item = Item {
            forward: None,
            ..item.clone()
        };
        for Field { name, value } in fields_of(&item) {
            if name != "description" {
                field(&mut lines, &name, &value);
            }
        }
        if let Some(rules) = rules_of(&item) {
            let indented = |rule: &String| format!("  {}", clean(rule));
            lines.push(String::new());
            lines.push("allow:".to_owned());
            lines.extend(rules.allow.iter().map(indented));
            lines.push("block:".to_owned());
            if rules.block.is_empty() {
                lines.push("  none".to_owned());
            }
            lines.extend(rules.block.iter().map(indented));
        }
    }
    let title = format!("{}  {}", clean(&target.kind), clean(&target.name));
    Content { title, lines }
}

/// The box of the key ?: the keys that the keys bar does not name, a line for each, and `keys` of those lines: the box
/// does what they do from the screen. `reconnect` says that a target of the table is selected, `secret` that it waits for
/// a secret that can be typed.
pub fn more_box(reconnect: bool, secret: bool) -> (Content, Vec<char>) {
    let shown = [
        (true, 'h', "history", "earlier runs"),
        (true, 'a', "agent", "connect an agent"),
        (reconnect, 'r', "reconnect", "the selected target"),
        (secret, 's', "secret", "type the missing secret"),
    ];
    let shown = shown.into_iter().filter(|(named, ..)| *named);
    let (keys, lines) = shown
        .map(|(_, key, name, what)| (key, format!("{key}  {name:<11}{what}")))
        .unzip();
    let title = "more".to_owned();
    (Content { title, lines }, keys)
}

#[cfg(test)]
mod tests;
