//! One call of the command kind, its arguments as the JavaScript gets them.

use crate::common::{env, now, object, text, texts};
use ksp_base::spans::Places;
use ksp_base::traits::{Decided, ForCheckCtx, Kind, OpenCtx, Opened, RecordCtx, ValidateCtx};
use ksp_base::{Env, answers, js, stand_ins};
use ksp_data::command::{self, CommandKind};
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

fn places(places: Option<Places>) -> Value {
    let Some(places) = places else { return Value::Null };
    let words: Vec<Value> = places
        .words
        .iter()
        .map(|w| json!({ "at": w.at, "length": w.length, "kept": w.kept }))
        .collect();
    json!({ "text": places.text, "words": words, "rawKept": places.raw_kept })
}

fn opened(of: &Value) -> Opened {
    let mut extras = ksp_base::Object::new();
    if let Some(program) = of.get("program") {
        extras.insert("program".into(), program.clone());
    }
    Opened {
        target: object(&of["target"]),
        extras,
        ..Opened::default()
    }
}

fn open(target: &Value, env: &Env) -> Value {
    let (_stop, stop) = tokio::sync::watch::channel(false);
    let ssh = stand_ins::StandInSsh::default();
    let files = stand_ins::StandInFiles::default();
    let target = object(target);
    let secrets = Env::new();
    let ctx = OpenCtx {
        env,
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
    match now(CommandKind.open(&target, ctx)) {
        Ok(opened) => json!({ "ok": true, "extras": opened.extras }),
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
    Ok(match function {
        "decide" => decision(CommandKind.decide(&target(), second, &env_of(a.get(2)))),
        "validate" => {
            let reviewers = object(&a[2]["reviewers"]);
            let mut seen_ports = BTreeSet::new();
            let mut ctx = ValidateCtx {
                reviewers: &reviewers,
                seen_ports: &mut seen_ports,
            };
            let mut entry = target();
            // A field that is `undefined` is one that the entry does not have: JSON has no such value.
            entry.retain(|_, value| !answers::is_undefined(value));
            let checked = CommandKind.validate(&entry, text(second), &mut ctx);
            Value::Object(checked.map_err(|e| e.0)?)
        }
        "agentSection" => CommandKind.agent_section(&target()).into(),
        "openingMessage" => CommandKind.opening_message(&target(), None).into(),
        "ruleWarnings" => json!(CommandKind.rule_warnings(&target()).unwrap_or_default()),
        "secrets" => {
            let named = CommandKind.secrets(&target());
            json!({ "env": named.env, "files": named.files })
        }
        "hiddenForms" => json!(CommandKind.hidden_forms(&target(), &env(second))),
        "wordPlaces" => places(CommandKind.word_places(first)),
        "open" => open(first, &env(&second["env"])),
        "forCheck" => {
            let env = env(&second["env"]);
            let ctx = ForCheckCtx {
                env: &env,
                secret_files: &[],
                secret_files_problem: None,
                route: None,
            };
            match CommandKind.for_check(&target(), &ctx) {
                Ok(target) => json!({ "target": target }),
                Err(refusal) => json!({ "refusal": refusal }),
            }
        }
        "doctor" => {
            let env = env(&second["env"]);
            let secrets = Env::new();
            let (_stop, stop) = tokio::sync::watch::channel(false);
            let at = opened(first);
            let checkup = now(CommandKind.doctor(ksp_base::traits::CheckCtx {
                env: &env,
                secrets: &secrets,
                time_limit: std::time::Duration::from_secs(1),
                stop,
                opened: &at,
                extra_ca_bundle: None,
            }));
            json!({ "ok": checkup.ok, "detail": checkup.detail })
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
            Value::Object(CommandKind.record(&opened(first), &ctx))
        }
        "downMessage" => CommandKind
            .down_message(&target(), text(second), &Opened::default())
            .into(),
        "resolveProgram" => match ksp_base::command::resolve_program(text(first), &env(second)) {
            Ok(program) => json!({ "program": program }),
            Err(error) => json!({ "error": error }),
        },
        "hasLookaround" => command::has_lookaround(text(first)).into(),
        "matchNamedFlags" => {
            let way = a.get(2).and_then(Value::as_u64).unwrap_or(0);
            let way = usize::try_from(way).unwrap_or(usize::MAX);
            json!(command::match_named_flags(&texts(first), text(second), way))
        }
        other => return Err(format!("no such call: {other}")),
    })
}
