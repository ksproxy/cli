//! The recorded answers of the Node version for src/kinds/local/index.js and scope.js.

use ksp_base::answers::{self, Thrown};
use ksp_base::traits::{CheckCtx, CommandCtx, Decided, ForCheckCtx, Kind, Opened, RecordCtx, ValidateCtx};
use ksp_base::{Env, Object, allowlist, js, spans};
use ksp_local::{LocalKind, scope};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

mod common;
use common::decision;

fn thrown(message: impl Into<String>) -> Thrown {
    Thrown::from(message.into())
}

fn object(value: &Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn texts(value: &Value) -> Vec<String> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().map(|v| text(v).to_owned()).collect()
}

fn env(value: &Value) -> Env {
    let mut env = Env::new();
    for (name, v) in object(value) {
        env.insert(name, text(&v).to_owned());
    }
    env
}

/// The kind does not wait for anything.
fn now<T>(future: impl Future<Output = T>) -> T {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("the local kind waited"),
    }
}

fn opened(target: &Value) -> Opened {
    Opened {
        target: object(target),
        extras: Object::new(),
        held: None,
        warn: None,
        notes: Vec::new(),
        unused_secrets: Vec::new(),
        tunnel: None,
    }
}

/// Two recorded calls have a rule that Node gave up after 100 ms and that ends in time here (DIFFERENCES.md,
/// `regex(...)` rules). Here the rule must simply not match; Node's answer goes back to the check.
fn node_ran_out_of_time(target: &Value, command: &Value, got: Value) -> Value {
    let slow = ".*.*.*.*.*.*.*.*.*.*.*.*x)";
    let allow = format!("regex(wc {slow}");
    let block = format!("regex(cat {slow}");
    if target["allow"] == json!([allow]) && text(command).len() > 900 && target["listedPrograms"].is_array() {
        assert_eq!(got["short"], "not on allowlist");
        return json!({
            "allowed": false,
            "reason": format!(
                "not on the allowlist for this target. Allowed: {allow}. The rule {allow} took longer than 100 ms on this command, so it was treated as not matching"
            ),
            "short": "regex rule too slow",
            "unmatched": true,
        });
    }
    if target["block"] == json!([block]) && text(command) == format!("cat {}", "a".repeat(30)) {
        assert_eq!(got["rule"], "cat *");
        return json!({
            "allowed": false,
            "blocked": true,
            "reason": format!(
                "blocked for this target: the rule block[0] {block} took longer than 100 ms on this command, so it counts as matching"
            ),
            "short": "blocked",
        });
    }
    got
}

#[test]
fn decide_answers_as_node() {
    answers::check_marked("kinds.local.index", "default.decide", |a, marking| {
        // A target that is no object cannot reach `decide`: its type rules it out.
        if a[0].is_null() {
            return Err(thrown("Cannot read properties of null (reading 'allow')"));
        }
        let target = object(&a[0]);
        // Node takes the environment of the process when none is given.
        let env = a.get(2).map_or_else(Env::from_process, env);
        let run = || LocalKind.decide(&target, &a[1], &env);
        let got = decision(if marking { allowlist::marked(run) } else { run() });
        Ok(node_ran_out_of_time(&a[0], &a[1], got))
    });
}

#[test]
fn validate_answers_as_node() {
    answers::check("kinds.local.index", "default.validate", |a| {
        let entry = object(&a[0]);
        let reviewers = object(&a[2]["reviewers"]);
        let mut seen_ports = BTreeSet::new();
        let mut ctx = ValidateCtx {
            reviewers: &reviewers,
            seen_ports: &mut seen_ports,
        };
        match LocalKind.validate(&entry, text(&a[1]), &mut ctx) {
            Ok(target) => Ok(Value::Object(target)),
            Err(e) => Err(thrown(e.0)),
        }
    });
}

#[test]
fn agent_section_and_texts_answer_as_node() {
    answers::check("kinds.local.index", "default.agentSection", |a| {
        Ok(LocalKind.agent_section(&object(&a[0])).into())
    });
    answers::check("kinds.local.index", "default.openingMessage", |a| {
        Ok(LocalKind.opening_message(&object(&a[0])).into())
    });
    answers::check("kinds.local.index", "default.downMessage", |a| {
        let at = opened(a.get(2).map_or(&Value::Null, |o| &o["target"]));
        Ok(LocalKind.down_message(&object(&a[0]), text(&a[1]), &at).into())
    });
    answers::check("kinds.local.index", "default.count", |a| {
        let at = opened(&a[1]["target"]);
        Ok(LocalKind
            .count(&object(&a[0]), &at, None)
            .map_or(Value::Null, Value::from))
    });
    answers::check("kinds.local.index", "default.ruleWarnings", |a| {
        Ok(json!(LocalKind.rule_warnings(&object(&a[0])).unwrap_or_default()))
    });
    answers::check("kinds.local.index", "default.reviewServerCheck", |a| {
        Ok(LocalKind.review_server_check(&object(&a[0]), &object(&a[1])).into())
    });
    answers::check("kinds.local.index", "default.scrubDirs", |a| {
        let targets: Vec<Object> = a[0]
            .as_array()
            .map(|list| list.iter().map(object).collect())
            .unwrap_or_default();
        let dirs = LocalKind.scrub_dirs(&targets);
        Ok(dirs
            .into_iter()
            .map(|(dir, label)| json!({ "dir": dir, "label": label }))
            .collect())
    });
    answers::check("kinds.local.index", "default.wordPlaces", |a| {
        let places = LocalKind.word_places(&a[0]).ok_or_else(|| thrown("none"))?;
        Ok(places_json(&places))
    });
}

fn places_json(places: &spans::Places) -> Value {
    let words: Vec<Value> = places
        .words
        .iter()
        .map(|w| json!({ "at": w.at, "length": w.length, "kept": w.kept }))
        .collect();
    json!({ "text": places.text, "words": words, "rawKept": places.raw_kept })
}

#[test]
fn record_command_and_checks_answer_as_node() {
    answers::check("kinds.local.index", "default.record", |a| {
        let at = opened(&a[0]["target"]);
        let env = env(&a[1]["env"]);
        let selected: Vec<Object> = a[1]["selected"]
            .as_array()
            .map(|list| list.iter().map(object).collect())
            .unwrap_or_default();
        let secret_files = texts(&a[1]["secretFiles"]);
        let ctx = RecordCtx {
            env: &env,
            selected: &selected,
            secret_files: &secret_files,
            reviewed: js::is_truthy(&a[1]["reviewed"]),
        };
        Ok(Value::Object(LocalKind.record(&at, &ctx)))
    });
    answers::check("kinds.local.index", "default.command", |a| {
        let env = env(&a[2]["env"]);
        let session = object(&a[2]["session"]);
        let mut decided: Decided = allowlist::Decision::Allowed {
            rule: String::new(),
            trace: None,
        }
        .into();
        decided.argv = Some(texts(&a[1]["argv"]));
        let ctx = CommandCtx {
            dir: text(&a[2]["dir"]),
            env: &env,
            session: &session,
            input: &Value::Null,
        };
        let spawn = LocalKind.command(&object(&a[0]), &decided, &ctx).map_err(thrown)?;
        let mut vars = Object::new();
        for name in ["PATH", "HOME", "LANG", "LC_ALL", "TMPDIR"] {
            if let Some(v) = spawn.env.get(name) {
                vars.insert(name.into(), v.clone().into());
            }
        }
        assert_eq!(vars.len(), spawn.env.len(), "a variable that Node does not give");
        Ok(json!({
            "program": spawn.program,
            "args": spawn.args,
            "options": { "cwd": spawn.cwd, "env": vars },
        }))
    });
    answers::check("kinds.local.index", "default.forCheck", |a| {
        let env = env(&a[1]["env"]);
        let secret_files = texts(&a[1]["secretFiles"]);
        let ctx = ForCheckCtx {
            env: &env,
            secret_files: &secret_files,
            secret_files_problem: a[1]["secretFilesProblem"].as_str(),
            route: None,
        };
        Ok(match LocalKind.for_check(&object(&a[0]), &ctx) {
            Ok(target) => json!({ "target": target }),
            Err(refusal) => json!({ "refusal": refusal }),
        })
    });
    answers::check("kinds.local.index", "default.doctor", |a| {
        let env = env(&a[1]["env"]);
        let secrets = Env::new();
        let (_stop, stop) = tokio::sync::watch::channel(false);
        let at = opened(&a[0]["target"]);
        let checkup = now(LocalKind.doctor(CheckCtx {
            env: &env,
            secrets: &secrets,
            time_limit: std::time::Duration::from_secs(1),
            stop,
            opened: &at,
            extra_ca_bundle: None,
        }));
        Ok(json!({ "ok": checkup.ok, "detail": checkup.detail }))
    });
}

#[test]
fn scope_answers_as_node() {
    answers::check("kinds.local.scope", "programNames", |a| {
        Ok(json!(scope::program_names(text(&a[0]))))
    });
    answers::check("kinds.local.scope", "actingPrograms", |a| {
        Ok(json!(scope::acting_programs(&texts(&a[0]))))
    });
    answers::check("kinds.local.scope", "argumentValues", |a| {
        Ok(json!(scope::argument_values(text(&a[0]))))
    });
    answers::check("kinds.local.scope", "programsOf", |a| {
        let paths = a[1].as_array().map(|_| texts(&a[1]));
        Ok(json!(scope::programs_of(&object(&a[0]), paths.as_deref())))
    });
    answers::check("kinds.local.scope", "sedScripts", |a| {
        let args = texts(&a[0]);
        Ok(match scope::sed_scripts(&args) {
            None => Value::Null,
            Some(scripts) => scripts
                .into_iter()
                .map(|s| s.map_or_else(answers::undefined, Value::from))
                .collect(),
        })
    });
    answers::check("kinds.local.scope", "sedScriptRefused", |a| {
        Ok(scope::sed_script_refused(a[0].as_str()).into())
    });
}
