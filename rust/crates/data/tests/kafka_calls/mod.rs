//! One call of the kafka kind, its arguments as the JavaScript gets them.

use crate::common::{env, now, object, text};
use ksp_base::traits::{Decided, ForCheckCtx, Kind, OpenCtx, Opened, RecordCtx, ValidateCtx};
use ksp_base::{Env, answers, js, stand_ins};
use ksp_data::kafka::KafkaKind;
use serde_json::{Value, json};
use std::collections::BTreeSet;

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

/// The opened entry: the target, with the other fields of the JavaScript as its extras.
pub fn opened(of: &Value) -> Opened {
    let mut extras = object(of);
    extras.shift_remove("kind");
    extras.shift_remove("target");
    Opened {
        target: object(&of["target"]),
        extras,
        ..Opened::default()
    }
}

fn open(target: &Value, ctx: &Value) -> Value {
    let (_stop, stop) = tokio::sync::watch::channel(false);
    let env = env(&ctx["env"]);
    let secrets = crate::common::env(&ctx["secrets"]);
    let ssh = stand_ins::StandInSsh::default();
    let files = stand_ins::StandInFiles::default();
    let target = object(target);
    let ctx = OpenCtx {
        env: &env,
        session_dir: "",
        secret_files: &[],
        secret_files_problem: None,
        prepared: None,
        secrets: &secrets,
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
        checking: false,
    };
    match now(KafkaKind::default().open(&target, ctx)) {
        Ok(opened) => {
            let mut extras = opened.extras.clone();
            // The JavaScript gives a filled target among the extras.
            if opened.target != target {
                extras.shift_remove("privatePaths");
                extras.insert("target".into(), opened.target.into());
                extras.extend(
                    opened
                        .extras
                        .get("privatePaths")
                        .map(|p| ("privatePaths".to_owned(), p.clone())),
                );
            }
            json!({ "ok": true, "extras": extras, "notes": opened.notes })
        }
        Err(failed) => json!({ "ok": false, "error": failed.error }),
    }
}

/// The environment of the recorded call; without one, Node took that of its process.
pub fn env_of(value: Option<&Value>) -> Env {
    value.filter(|v| v.is_object()).map_or_else(Env::from_process, env)
}

/// What the JavaScript gives for the call, or the message of the error that it throws.
pub fn call(function: &str, a: &[Value]) -> Result<Value, String> {
    let first = a.first().unwrap_or(&Value::Null);
    let second = a.get(1).unwrap_or(&Value::Null);
    let target = || object(first);
    let kind = KafkaKind::default();
    Ok(match function {
        "decide" => decision(kind.decide(&target(), second, &env_of(a.get(2)))),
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
        "secretFiles" => {
            let entries: Vec<_> = first
                .as_array()
                .map(|l| l.iter().map(object).collect())
                .unwrap_or_default();
            let mut files: Vec<Value> = kind.secret_files(&entries).into_iter().map(Value::from).collect();
            // Node lists `undefined` for an entry without the field; a list of texts holds none.
            let without = entries.iter().filter(|e| !e.contains_key("clientConfig")).count();
            files.extend(std::iter::repeat_n(answers::undefined(), without));
            files.into()
        }
        // The recording holds the opened target with what `hiddenNow` reads of it.
        "hiddenNow" => {
            let at = if answers::is_undefined(first) {
                Opened::default()
            } else {
                opened(first)
            };
            json!(kind.hidden_now(&at))
        }
        "open" => open(first, second),
        "forCheck" => {
            let env = env(&second["env"]);
            let ctx = ForCheckCtx {
                env: &env,
                secret_files: &[],
                secret_files_problem: None,
                route: None,
            };
            match kind.for_check(&target(), &ctx) {
                Ok(target) => json!({ "target": target }),
                Err(refusal) => json!({ "refusal": refusal }),
            }
        }
        "record" => {
            let env = env(&second["env"]);
            let selected = Vec::new();
            let ctx = RecordCtx {
                env: &env,
                selected: &selected,
                secret_files: &[],
                reviewed: js::is_truthy(&second["reviewed"]),
            };
            Value::Object(kind.record(&opened(first), &ctx))
        }
        "downMessage" => kind.down_message(&target(), "", &Opened::default()).into(),
        other => return Err(format!("no such call: {other}")),
    })
}
