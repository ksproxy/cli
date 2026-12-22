//! What several tests of this crate use.

#![allow(dead_code)]

use ksp_base::allowlist;
use ksp_base::traits::{
    CheckCtx, CommandCtx, Decided, ForCheckCtx, Kind, OpenCtx, Opened, RecordCtx, SecretFiles, ValidateCtx,
};
use ksp_base::{Env, Object, js, stand_ins};
use ksp_local::LocalKind;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::future::Future;
use std::os::unix::fs::symlink;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

pub fn object(value: &Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

pub fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

pub fn texts(value: &Value) -> Vec<String> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().map(|v| text(v).to_owned()).collect()
}

pub fn objects(value: &Value) -> Vec<Object> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().map(object).collect()
}

pub fn env(value: &Value) -> Env {
    let mut env = Env::new();
    for (name, v) in object(value) {
        env.insert(name, text(&v).to_owned());
    }
    env
}

/// The kind does not wait for anything.
pub fn now<T>(future: impl Future<Output = T>) -> T {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("the local kind waited"),
    }
}

pub fn opened(target: &Value) -> Opened {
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

/// The result of decideLocal, its keys in the order of the JavaScript.
pub fn decision(decided: Decided) -> Value {
    let mut out = object(&decided.ruled.to_json());
    // An allowed call gets its trace after `argv`; a refusal has it before what is added to it.
    let trace = decided.ruled.is_allowed().then(|| out.shift_remove("trace")).flatten();
    if let Some(argv) = decided.argv {
        out.insert("argv".into(), json!(argv));
    }
    if let Some(why) = decided.not_reviewed {
        out.insert("notReviewed".into(), json!(why));
    }
    if let Some(trace) = trace {
        out.insert("trace".into(), trace);
    }
    Value::Object(out)
}

pub fn decide(target: &Value, command: &Value, env: &Env) -> Value {
    decision(LocalKind.decide(&object(target), command, env))
}

fn open(target: &Value, ctx: &Value) -> Value {
    let env = env(&ctx["env"]);
    let secret_files = texts(&ctx["secretFiles"]);
    let target = object(target);
    let (_stop, stop) = tokio::sync::watch::channel(false);
    let ssh = stand_ins::StandInSsh::default();
    let files = stand_ins::StandInFiles::default();
    let secrets = Env::new();
    let ctx = OpenCtx {
        env: &env,
        session_dir: "",
        secret_files: &secret_files,
        secret_files_problem: ctx["secretFilesProblem"].as_str(),
        prepared: None,
        secrets: &secrets,
        stop,
        say: std::sync::Arc::new(|_, _| {}),
        ssh: &ssh,
        files: &files as &dyn SecretFiles,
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
    match now(LocalKind.open(&target, ctx)) {
        Ok(opened) if opened.notes.is_empty() => json!({ "ok": true, "extras": opened.extras }),
        Ok(opened) => json!({ "ok": true, "extras": opened.extras, "notes": opened.notes }),
        Err(failed) => json!({ "ok": false, "error": failed.error }),
    }
}

/// Two recorded calls have a rule that Node gave up after 100 ms and that ends in time here (DIFFERENCES.md,
/// `regex(...)` rules). Here the rule must simply not match; Node's answer goes back to the check.
pub fn node_ran_out_of_time(target: &Value, command: &Value, got: Value) -> Value {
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

/// One call of the kind, its arguments as record.mjs writes them: what the JavaScript gives, or the message of the
/// error that it throws.
pub fn call(function: &str, a: &[Value]) -> Result<Value, String> {
    let first = a.first().unwrap_or(&Value::Null);
    let second = a.get(1).unwrap_or(&Value::Null);
    Ok(match function {
        "decide" => decide(first, second, &env(&a[2])),
        "validate" => {
            let reviewers = object(&a[2]["reviewers"]);
            let mut seen_ports = BTreeSet::new();
            let mut ctx = ValidateCtx {
                reviewers: &reviewers,
                seen_ports: &mut seen_ports,
            };
            let target = LocalKind.validate(&object(first), text(second), &mut ctx);
            Value::Object(target.map_err(|e| e.0)?)
        }
        "agentSection" => LocalKind.agent_section(&object(first)).into(),
        "openingMessage" => LocalKind.opening_message(&object(first)).into(),
        "ruleWarnings" => json!(LocalKind.rule_warnings(&object(first)).unwrap_or_default()),
        "count" => LocalKind
            .count(&object(first), &opened(first), None)
            .map_or(Value::Null, Value::from),
        "reviewServerCheck" => LocalKind.review_server_check(&object(first), &object(second)).into(),
        "scrubDirs" => LocalKind
            .scrub_dirs(&objects(first))
            .into_iter()
            .map(|(dir, label)| json!({ "dir": dir, "label": label }))
            .collect(),
        "record" => {
            let env = env(&second["env"]);
            let selected = objects(&second["selected"]);
            let secret_files = texts(&second["secretFiles"]);
            let ctx = RecordCtx {
                env: &env,
                selected: &selected,
                secret_files: &secret_files,
                reviewed: js::is_truthy(&second["reviewed"]),
            };
            Value::Object(LocalKind.record(&opened(first), &ctx))
        }
        "command" => {
            let ctx_of = &a[2];
            let env = env(&ctx_of["env"]);
            let session = object(&ctx_of["session"]);
            let mut decided: Decided = allowlist::Decision::Allowed {
                rule: String::new(),
                trace: None,
            }
            .into();
            decided.argv = Some(texts(&second["argv"]));
            let ctx = CommandCtx {
                dir: text(&ctx_of["dir"]),
                env: &env,
                session: &session,
                input: &Value::Null,
            };
            let spawn = LocalKind.command(&object(first), &decided, &ctx)?;
            // In the order of `minimalEnv`.
            let mut vars = Object::new();
            for name in ["PATH", "HOME", "LANG", "LC_ALL", "TMPDIR"] {
                if let Some(v) = spawn.env.get(name) {
                    vars.insert(name.into(), v.clone().into());
                }
            }
            assert_eq!(vars.len(), spawn.env.len(), "a variable that Node does not give");
            json!({
                "program": spawn.program,
                "args": spawn.args,
                "options": { "cwd": spawn.cwd, "env": vars },
            })
        }
        "forCheck" => {
            let env = env(&second["env"]);
            let secret_files = texts(&second["secretFiles"]);
            let ctx = ForCheckCtx {
                env: &env,
                secret_files: &secret_files,
                secret_files_problem: second["secretFilesProblem"].as_str(),
                route: None,
            };
            match LocalKind.for_check(&object(first), &ctx) {
                Ok(target) => json!({ "target": target }),
                Err(refusal) => json!({ "refusal": refusal }),
            }
        }
        "doctor" => {
            let env = env(&second["env"]);
            let secrets = Env::new();
            let (_stop, stop) = tokio::sync::watch::channel(false);
            let at = opened(first);
            let checkup = now(LocalKind.doctor(CheckCtx {
                env: &env,
                secrets: &secrets,
                time_limit: std::time::Duration::from_secs(1),
                stop,
                opened: &at,
                extra_ca_bundle: None,
            }));
            json!({ "ok": checkup.ok, "detail": checkup.detail })
        }
        "open" => open(first, second),
        "state" => now(LocalKind.state(&object(first), &Env::new())).into(),
        "downMessage" => LocalKind
            .down_message(&object(first), text(second), &opened(&Value::Null))
            .into(),
        "wordPlaces" => {
            let places = LocalKind.word_places(first).ok_or("none")?;
            let words: Vec<Value> = places
                .words
                .iter()
                .map(|w| json!({ "at": w.at, "length": w.length, "kept": w.kept }))
                .collect();
            json!({ "text": places.text, "words": words, "rawKept": places.raw_kept })
        }
        other => panic!("no such call: {other}"),
    })
}

/// A folder of one test, removed when it goes out of scope. `path` is its real path.
pub struct Scratch {
    pub path: String,
}

impl Scratch {
    pub fn new(name: &str) -> Self {
        Self::of_length(name, 0)
    }

    /// The path of the folder has at least `length` characters.
    pub fn of_length(name: &str, length: usize) -> Self {
        let mut dir = std::env::temp_dir().join(format!("ksp-local-{}-{name}", std::process::id()));
        let short = length.saturating_sub(dir.as_os_str().len());
        if short > 0 {
            let name = format!("ksp-local-{}-{name}{}", std::process::id(), "x".repeat(short));
            dir = std::env::temp_dir().join(name);
        }
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch folder");
        let real = fs::canonicalize(&dir).expect("its real path");
        Scratch {
            path: real.to_str().expect("UTF-8").to_owned(),
        }
    }

    pub fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.path)
    }

    pub fn dir(&self, name: &str) -> String {
        fs::create_dir_all(self.at(name)).expect("a folder");
        self.at(name)
    }

    pub fn file(&self, name: &str, text: &str) -> String {
        fs::write(self.at(name), text).expect("a file");
        self.at(name)
    }

    pub fn link(&self, to: &str, name: &str) {
        symlink(to, self.at(name)).expect("a link");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
