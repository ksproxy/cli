//! A `command` kind that makes own kinds, with what the agent side reads of `ownKind` of src/kinds/own.js. The kind
//! itself is of the part data, which this part does not depend on.

use ksp_base::traits::{Boxed, Decided, Detail, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, RecordCtx};
use ksp_base::traits::{Tool, ValidateCtx};
use ksp_base::{Env, Object, checks};
use serde_json::{Value, json};
use std::sync::Arc;

pub const TOOL_TEXT: &str = "Run one command of a command target";

struct Own {
    names: &'static Names,
    tool: &'static Tool,
    description: String,
    bullet: &'static str,
}

struct Command(Arc<dyn Kind>);

fn kept(text: &str) -> &'static str {
    ksp_base::own::intern(text)
}

fn own(name: &str, label: Option<&str>, description: Option<&str>) -> Arc<dyn Kind> {
    let key = kept(name);
    let tool = kept(&format!("{name}_exec"));
    let description = description.unwrap_or(TOOL_TEXT).to_owned();
    let line = description.lines().collect::<Vec<_>>().join(" ");
    Arc::new(Own {
        names: Box::leak(Box::new(Names {
            key,
            flag: None,
            label: kept(label.unwrap_or(&name[..name.len().min(4)])),
            word: key,
            noun: kept(&format!("{name} target")),
            count_noun: kept(&format!("{name} target(s)")),
        })),
        tool: Box::leak(Box::new(Tool {
            name: tool,
            name_key: "target",
            detail_key: "command",
            detail: Detail::Text,
        })),
        bullet: kept(&format!("- `{tool} {{ target, command, timeout_seconds? }}` - {line}")),
        description,
    })
}

macro_rules! unused {
    () => {
        fn sample(&self) -> Vec<Object> {
            Vec::new()
        }
        fn validate(&self, entry: &Object, _: &str, _: &mut ValidateCtx<'_>) -> checks::Checked<Object> {
            Ok(entry.clone())
        }
        fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
            String::new()
        }
        fn open<'a>(&'a self, target: &'a Object, _: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
            Box::pin(async move {
                Ok(Opened {
                    target: target.clone(),
                    ..Opened::default()
                })
            })
        }
        fn record(&self, opened: &Opened, _: &RecordCtx<'_>) -> Object {
            opened.target.clone()
        }
        fn down_message(&self, _: &Object, state: &str, _: &Opened) -> String {
            state.to_owned()
        }
        fn back_message(&self) -> &'static str {
            ""
        }
        fn decide(&self, _: &Object, _: &Value, _: &Env) -> Decided {
            unreachable!("the session decides")
        }
    };
}

impl Kind for Own {
    unused!();
    fn names(&self) -> &'static Names {
        self.names
    }
    fn tool(&self) -> &'static Tool {
        self.tool
    }
    fn base_key(&self) -> &'static str {
        "command"
    }
    fn definition(&self) -> Value {
        json!({"name": self.tool.name, "description": self.description, "inputSchema": {"type": "object",
            "properties": {"target": {"type": "string", "description": "Target name"}}}})
    }
    fn brokered(&self) -> bool {
        true
    }
    fn tool_bullet(&self) -> &'static str {
        self.bullet
    }
    fn cut_hint(&self) -> Option<&'static str> {
        Some("a narrower command or option")
    }
    fn agent_section(&self, target: &Object) -> String {
        let name = target.get("name").and_then(Value::as_str).unwrap_or_default();
        format!("### {} `{name}`", self.names.noun)
    }
}

impl Kind for Command {
    unused!();
    fn names(&self) -> &'static Names {
        self.0.names()
    }
    fn tool(&self) -> &'static Tool {
        self.0.tool()
    }
    fn definition(&self) -> Value {
        self.0.definition()
    }
    fn listed(&self) -> bool {
        self.0.listed()
    }
    fn brokered(&self) -> bool {
        self.0.brokered()
    }
    fn tool_bullet(&self) -> &'static str {
        self.0.tool_bullet()
    }
    fn own_kind(
        &self,
        name: &str,
        label: Option<&str>,
        description: Option<&str>,
        _definition: &Object,
    ) -> Option<Arc<dyn Kind>> {
        Some(own(name, label, description))
    }
    fn agent_section(&self, target: &Object) -> String {
        self.0.agent_section(target)
    }
}

/// `kinds` with a `command` kind that makes own kinds.
pub fn making_own(kinds: Kinds) -> Kinds {
    let wrap = |kind: Arc<dyn Kind>| {
        if kind.names().key == "command" {
            Arc::new(Command(kind)) as Arc<dyn Kind>
        } else {
            kind
        }
    };
    Kinds(kinds.0.into_iter().map(wrap).collect())
}
