//! `ownKind` of src/kinds/own.js: a command kind under the name of the owner, with the program, the fixed arguments and
//! the ping of its definition. What a call does is that of the command kind.

use ksp_base::checks::{self, Checked};
use ksp_base::own::{default_label, intern};
use ksp_base::spans::Places;
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Checkup, Decided, Detail, ForCheckCtx, Kind, Names, OpenCtx, OpenFailed, Opened,
    Performed, ProbeEvery, RecordCtx, Secrets, Tool, ValidateCtx,
};
use ksp_base::{Env, Object};
use serde_json::{Value, json};

use super::{CommandKind, section, validate_as};

const TARGET_KEYS: [&str; 7] = ["name", "args", "env", "description", "allow", "block", "review"];
const TOOL_TEXT: &str = "Run one command of a command target the user opened. The user fixed the program and its first arguments; give the words that follow, separated by spaces. Each command is checked against the target's allowlist and logged; shell syntax is not accepted.";

/// The names and the tool are kept once for each distinct value, for as long as the process.
struct Named {
    names: &'static Names,
    tool: &'static Tool,
}

fn named(name: &str, label: &str) -> Named {
    use std::collections::HashMap;
    use std::sync::{Mutex, PoisonError};
    type Key = (&'static str, &'static str);
    static KEPT: Mutex<Option<HashMap<Key, (&'static Names, &'static Tool)>>> = Mutex::new(None);
    let key = intern(name);
    let label = intern(label);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let (names, tool) = *kept
        .get_or_insert_with(HashMap::new)
        .entry((key, label))
        .or_insert_with(|| {
            let names = Names {
                key,
                flag: None,
                label,
                word: key,
                noun: intern(&format!("{key} target")),
                count_noun: intern(&format!("{key} target(s)")),
            };
            let tool = Tool {
                name: intern(&format!("{key}_exec")),
                name_key: "target",
                detail_key: "command",
                detail: Detail::Text,
            };
            (Box::leak(Box::new(names)), Box::leak(Box::new(tool)))
        });
    Named { names, tool }
}

pub(super) struct OwnKind {
    named: Named,
    description: Option<String>,
    bullet: &'static str,
    /// `program`, `args`, `ping` and `pingEvery` of the definition; empty for a kind of a session file.
    definition: Object,
}

impl OwnKind {
    pub(super) fn new(name: &str, label: Option<&str>, description: Option<&str>, definition: &Object) -> Self {
        let label = label.map_or_else(|| default_label(name), str::to_owned);
        let named = named(name, &label);
        // Each run of line ends is one space.
        let mut text = String::new();
        let mut in_run = false;
        for c in description.unwrap_or(TOOL_TEXT).chars() {
            let end = matches!(c, '\r' | '\n' | '\u{2028}' | '\u{2029}');
            if !end {
                text.push(c);
            } else if !in_run {
                text.push(' ');
            }
            in_run = end;
        }
        let tool = named.tool.name;
        let bullet = intern(&format!("- `{tool} {{ target, command, timeout_seconds? }}` - {text}"));
        OwnKind {
            named,
            description: description.map(str::to_owned),
            bullet,
            definition: definition.clone(),
        }
    }
}

impl Kind for OwnKind {
    fn names(&self) -> &'static Names {
        self.named.names
    }

    fn tool(&self) -> &'static Tool {
        self.named.tool
    }

    fn base_key(&self) -> &'static str {
        "command"
    }

    fn own_description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    fn definition(&self) -> Value {
        let mut definition = CommandKind.definition();
        definition["name"] = self.named.tool.name.into();
        definition["description"] = self.description.as_deref().unwrap_or(TOOL_TEXT).into();
        definition
    }

    fn tool_bullet(&self) -> &'static str {
        self.bullet
    }

    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }

    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        checks::check_keys(entry, &TARGET_KEYS, place)?;
        let mut all = entry.clone();
        for key in ["program", "ping", "pingEvery"] {
            if let Some(value) = self.definition.get(key) {
                all.insert(key.to_owned(), value.clone());
            }
        }
        // The arguments of the kind come first. A value that is no list goes on as it is, so that the check refuses it.
        let args = match entry.get("args") {
            Some(Value::Array(more)) => {
                let first = self.definition.get("args").and_then(Value::as_array);
                json!(first.into_iter().flatten().chain(more).collect::<Vec<_>>())
            }
            Some(other) => other.clone(),
            None => match self.definition.get("args") {
                Some(first) if first.is_array() => first.clone(),
                _ => json!([]),
            },
        };
        all.insert("args".to_owned(), args);
        validate_as(self.named.names.key, &all, place, ctx)
    }

    fn secrets(&self, target: &Object) -> Secrets {
        CommandKind.secrets(target)
    }

    fn opening_message(&self, target: &Object, extra_ca_bundle: Option<&str>) -> String {
        CommandKind.opening_message(target, extra_ca_bundle)
    }

    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        // The command kind has no fields: its future borrows nothing of it.
        const COMMAND: &CommandKind = &CommandKind;
        COMMAND.open(target, ctx)
    }

    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        const COMMAND: &CommandKind = &CommandKind;
        COMMAND.doctor(ctx)
    }

    fn probe<'a>(&'a self, target: &'a Object, ctx: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        const COMMAND: &CommandKind = &CommandKind;
        COMMAND.probe(target, ctx)
    }

    fn probe_every(&self, opened: &Opened) -> ProbeEvery {
        CommandKind.probe_every(opened)
    }

    fn up_message(&self, opened: &Opened) -> Option<String> {
        CommandKind.up_message(opened)
    }

    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        let mut record = CommandKind.record(opened, ctx);
        record.insert("kind".to_owned(), self.named.names.key.into());
        record
    }

    fn down_message(&self, target: &Object, state: &str, opened: &Opened) -> String {
        CommandKind.down_message(target, state, opened)
    }

    fn back_message(&self) -> &'static str {
        CommandKind.back_message()
    }

    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        CommandKind.decide(target, input, env)
    }

    fn has_word_places(&self) -> bool {
        CommandKind.has_word_places()
    }

    fn word_places(&self, input: &Value) -> Option<Places> {
        CommandKind.word_places(input)
    }

    fn brokered(&self) -> bool {
        true
    }

    fn perform<'a>(
        &'a self,
        target: &'a Object,
        decided: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        const COMMAND: &CommandKind = &CommandKind;
        COMMAND.perform(target, decided, ctx)
    }

    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        CommandKind.rule_warnings(target)
    }

    fn hidden_forms(&self, target: &Object, secrets: &Env) -> Vec<String> {
        CommandKind.hidden_forms(target, secrets)
    }

    fn for_check(&self, target: &Object, ctx: &ForCheckCtx<'_>) -> Result<Object, String> {
        CommandKind.for_check(target, ctx)
    }

    fn cut_hint(&self) -> Option<&'static str> {
        CommandKind.cut_hint()
    }

    fn agent_section(&self, target: &Object) -> String {
        section(target, self.named.names.noun, self.named.tool.name)
    }
}
