//! One call of the redis kind, its arguments as the JavaScript gets them.

use crate::common::{env, now, object, text};
use ksp_base::resp::escape_text;
use ksp_base::traits::{Decided, Kind, OpenCtx, Opened, RecordCtx, ValidateCtx};
use ksp_base::{Env, answers, js, stand_ins};
use ksp_data::redis::RedisKind;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub fn opened(target: &Value) -> Opened {
    Opened {
        target: object(target),
        ..Opened::default()
    }
}

fn open(target: &Value, secrets: &Env) -> Value {
    let (_stop, stop) = tokio::sync::watch::channel(false);
    let env = Env::new();
    let ssh = stand_ins::StandInSsh::default();
    let files = stand_ins::StandInFiles::default();
    let target = object(target);
    let ctx = OpenCtx {
        env: &env,
        session_dir: "",
        secret_files: &[],
        secret_files_problem: None,
        prepared: None,
        secrets,
        stop,
        say: std::sync::Arc::new(|_, _| {}),
        ssh: std::sync::Arc::new(ssh),
        files: std::sync::Arc::new(files),
        tunnel: None,
        login: None,
        on_refused: None,
        askpass: None,
        missing_secrets: None,
        reconnect: false,
        extra_ca_bundle: None,
        verbose: false,
        in_screen: false,
    };
    match now(RedisKind.open(&target, ctx)) {
        Ok(opened) if opened.notes.is_empty() => json!({ "ok": true, "extras": opened.extras }),
        Ok(opened) => json!({ "ok": true, "extras": opened.extras, "notes": opened.notes }),
        Err(failed) => json!({ "ok": false, "error": failed.error }),
    }
}

/// The JavaScript spreads the allowed decision of the rules, so its trace stands before `argv`.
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

/// Node lists the forms of the values in the order of the object of secrets, which `Env` does not keep: here they are
/// put into that order. The order changes nothing about what is hidden.
fn hidden_forms(target: &Value, secrets: &Value) -> Vec<String> {
    let mut forms = RedisKind.hidden_forms(&object(target), &env(secrets));
    let given: Vec<String> = object(secrets).values().map(|v| escape_text(text(v))).collect();
    let count = given.len().min(forms.len());
    forms[..count].sort_by_key(|form| given.iter().position(|one| one == form));
    forms
}

/// What the JavaScript gives for the call, or the message of the error that it throws.
pub fn call(function: &str, a: &[Value]) -> Result<Value, String> {
    let first = a.first().unwrap_or(&Value::Null);
    let second = a.get(1).unwrap_or(&Value::Null);
    Ok(match function {
        "decide" => decision(RedisKind.decide(&object(first), second, &Env::new())),
        "validate" => {
            let reviewers = object(&a[2]["reviewers"]);
            let mut seen_ports = BTreeSet::new();
            let mut ctx = ValidateCtx {
                reviewers: &reviewers,
                seen_ports: &mut seen_ports,
            };
            let mut entry = object(first);
            // A field that is `undefined` is one that the entry does not have: JSON has no such value.
            entry.retain(|_, value| !answers::is_undefined(value));
            let target = RedisKind.validate(&entry, text(second), &mut ctx);
            Value::Object(target.map_err(|e| e.0)?)
        }
        "agentSection" => RedisKind.agent_section(&object(first)).into(),
        "openingMessage" => RedisKind.opening_message(&object(first), None).into(),
        "ruleWarnings" => json!(RedisKind.rule_warnings(&object(first)).unwrap_or_default()),
        "secrets" => {
            let named = RedisKind.secrets(&object(first));
            let mut out = json!({ "env": named.env, "files": named.files });
            if !named.users.is_empty() {
                out["users"] = json!(named.users);
            }
            out
        }
        "hiddenForms" => json!(hidden_forms(first, second)),
        "userForms" => json!(RedisKind.user_forms(&object(first), &env(second))),
        "valueProblem" => json!(RedisKind.value_problem(&object(first), &env(second), false)),
        "tunnelTo" => match RedisKind.tunnel_to(&object(first), &env(second)) {
            Ok(to) => json!(to),
            Err(error) => json!({ "error": error }),
        },
        "tunnelChecksCertificate" => RedisKind.tunnel_checks_certificate(&object(first)).into(),
        "open" => open(first, &env(&second["secrets"])),
        "record" => {
            let env = env(&second["env"]);
            let selected = Vec::new();
            let ctx = RecordCtx {
                env: &env,
                selected: &selected,
                secret_files: &[],
                reviewed: js::is_truthy(&second["reviewed"]),
            };
            Value::Object(RedisKind.record(&opened(&first["target"]), &ctx))
        }
        "downMessage" => RedisKind
            .down_message(&object(first), text(second), &Opened::default())
            .into(),
        other => return Err(format!("no such call: {other}")),
    })
}
