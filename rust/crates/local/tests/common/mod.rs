//! What several tests of this crate use.

#![allow(dead_code)]

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::allowlist;
use ksp_base::traits::{CheckCtx, CommandCtx, Decided, ForCheckCtx, Kind, OpenCtx, Opened, RecordCtx, ValidateCtx};
use ksp_base::{Env, Object, answers, js, stand_ins};
use ksp_local::LocalKind;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::future::Future;
use std::os::unix::fs::{PermissionsExt, symlink};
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

/// The system that the answers of the tests were recorded on. The calls are decided for it on every system.
pub const RECORDED_ON: &str = "linux";

pub fn decide_on(target: &Value, command: &Value, env: &Env, platform: &Value) -> Value {
    let platform = platform.as_str().unwrap_or(RECORDED_ON);
    LocalKind.decide_on(&object(target), command, env, platform).to_json()
}

/// `decide` for the system that the test runs on.
pub fn decide(target: &Value, command: &Value, env: &Env) -> Value {
    LocalKind.decide(&object(target), command, env).to_json()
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
    match now(LocalKind.open(&target, ctx)) {
        Ok(opened) if opened.notes.is_empty() => json!({ "ok": true, "extras": opened.extras }),
        Ok(opened) => json!({ "ok": true, "extras": opened.extras, "notes": opened.notes }),
        Err(failed) => json!({ "ok": false, "error": failed.error }),
    }
}

/// Two recorded calls have a rule that Node gave up after 100 ms and that may end in time here (DIFFERENCES.md,
/// `regex(...)` rules). Here the rule then does not match, and Node's answer goes back to the check. Where the rule is
/// too slow here too, only the number of milliseconds differs.
pub fn node_ran_out_of_time(target: &Value, command: &Value, got: Value) -> Value {
    let got = answers::in_node_words(got);
    let slow = ".*.*.*.*.*.*.*.*.*.*.*.*x)";
    let allow = format!("regex(wc {slow}");
    let block = format!("regex(cat {slow}");
    let long = text(command).len() > 900 && target["listedPrograms"].is_array();
    if target["allow"] == json!([allow]) && long && got["short"] == "not on allowlist" {
        return json!({
            "allowed": false,
            "reason": format!(
                "not on the allowlist for this target. Allowed: {allow}. The rule {allow} took longer than 100 ms on this command, so it was treated as not matching"
            ),
            "short": "regex rule too slow",
            "unmatched": true,
        });
    }
    let short = text(command) == format!("cat {}", "a".repeat(30));
    if target["block"] == json!([block]) && short && got["rule"] == "cat *" {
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
        "decide" => decide_on(first, second, &env(&a[2]), a.get(3).unwrap_or(&Value::Null)),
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
        "openingMessage" => LocalKind.opening_message(&object(first), None).into(),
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

    /// The path of the folder has at least `length` characters. It is under the real `/tmp`, which is short on every
    /// system and `/private/tmp` on macOS.
    pub fn of_length(name: &str, length: usize) -> Self {
        let tmp = fs::canonicalize("/tmp").expect("/tmp");
        let mut path = format!("{}/kl-{}-{name}", tmp.to_str().expect("UTF-8"), tmp_names::tag());
        path.extend(std::iter::repeat_n('x', length.saturating_sub(path.len())));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("a scratch folder");
        Scratch { path }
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
        // A case can lock a folder, which only root could then empty.
        unlock(std::path::Path::new(&self.path));
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn unlock(dir: &std::path::Path) {
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o755));
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            unlock(&entry.path());
        }
    }
}

/// Whether the spelling `/System/Volumes/Data/tmp/...` misses the link that `/tmp` is, as on a Mac: the data volume
/// holds no `tmp`, so such a folder is not followed to `/private/tmp`, while the path of a word in it is.
pub fn data_volume_misses_tmp() -> bool {
    let link = fs::symlink_metadata("/tmp").is_ok_and(|tmp| tmp.is_symlink());
    link && !std::path::Path::new("/System/Volumes/Data/tmp").exists()
}
