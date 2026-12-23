//! One call of the mongodb kind or its document reader, the arguments as the JavaScript gets them.

use crate::common::{env, object, text, texts};
use ksp_base::answers;
use ksp_base::traits::{Decided, Kind, Opened, RecordCtx, ValidateCtx};
use ksp_base::{Env, js};
use ksp_data::mongodb::MongodbKind;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The JavaScript spreads the decision of the rules, so its trace stands before `argv` and `notReviewed`.
pub fn decision(decided: Decided) -> Value {
    let mut out = object(&decided.to_json());
    if decided.is_allowed()
        && let Some(argv) = out.shift_remove("argv")
    {
        let trace = out.shift_remove("trace");
        out.extend(trace.map(|trace| ("trace".to_owned(), trace)));
        out.insert("argv".into(), argv);
    }
    out.into()
}

/// A field that is `undefined` is one that the object does not have: JSON has no such value.
fn defined(value: &Value) -> Value {
    match value.as_object() {
        Some(object) => {
            let mut object = object.clone();
            object.retain(|_, value| !answers::is_undefined(value));
            object.into()
        }
        None => value.clone(),
    }
}

/// What the JavaScript gives for a call of the kind, or the message of the error that it throws.
pub fn call(function: &str, a: &[Value]) -> Result<Value, String> {
    let first = a.first().unwrap_or(&Value::Null);
    let second = a.get(1).unwrap_or(&Value::Null);
    let target = || object(first);
    let kind = MongodbKind;
    Ok(match function {
        "decide" => decision(kind.decide(&target(), &defined(second), &Env::new())),
        "validate" => {
            let reviewers = object(&a[2]["reviewers"]);
            let mut seen_ports = BTreeSet::new();
            let mut ctx = ValidateCtx {
                reviewers: &reviewers,
                seen_ports: &mut seen_ports,
            };
            let mut entry = target();
            entry.retain(|_, value| !answers::is_undefined(value));
            Value::Object(kind.validate(&entry, text(second), &mut ctx).map_err(|e| e.0)?)
        }
        "agentSection" => kind.agent_section(&target()).into(),
        "openingMessage" => kind.opening_message(&target(), None).into(),
        "ruleWarnings" => json!(kind.rule_warnings(&target()).unwrap_or_default()),
        "secrets" => {
            let named = kind.secrets(&target());
            json!({ "env": named.env, "files": named.files })
        }
        "hiddenForms" => json!(kind.hidden_forms(&target(), &env(second))),
        "valueProblem" => json!(kind.value_problem(&target(), &env(second), false)),
        // Without its secret the JavaScript throws here; the port refuses with a text of its own.
        "tunnelTo" if second.get(target()["uriEnv"].as_str().unwrap_or_default()).is_none() => {
            assert!(kind.tunnel_to(&target(), &env(second)).is_err());
            return Err("Cannot read properties of undefined (reading 'startsWith')".to_owned());
        }
        "tunnelTo" => match kind.tunnel_to(&target(), &env(second)) {
            Ok(address) => address.into(),
            Err(error) => json!({ "error": error }),
        },
        "checkInput" => kind.check_input(&texts(first)),
        "tool.auditedDetail" => kind.audited_detail(first).unwrap_or(Value::Null),
        "tool.detailText" => kind.detail_text(&target()).unwrap_or_default().into(),
        "record" => {
            let env = env(&second["env"]);
            let selected = Vec::new();
            let ctx = RecordCtx {
                env: &env,
                selected: &selected,
                secret_files: &[],
                reviewed: js::is_truthy(&second["reviewed"]),
            };
            let mut extras = ksp_base::Object::new();
            if let Some(program) = first.get("program") {
                extras.insert("program".into(), program.clone());
            }
            let opened = Opened {
                target: object(&first["target"]),
                extras,
                ..Opened::default()
            };
            Value::Object(kind.record(&opened, &ctx))
        }
        "downMessage" => kind.down_message(&target(), "", &Opened::default()).into(),
        other => return Err(format!("no such call: {other}")),
    })
}
