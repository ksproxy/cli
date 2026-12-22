//! What several tests of this crate use.

#![allow(dead_code)]

use ksp_base::allowlist::Decision;
use ksp_base::traits::{CommandCtx, Decided, Kind, Opened, RecordCtx, ValidateCtx};
use ksp_base::{Env, Object, answers, js};
use ksp_ssh::{SshKind, tunnel};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub fn object(value: &Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

pub fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// The items of a list as `String(item)` gives them; none for what is no list.
pub fn texts(value: &Value) -> Vec<String> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().map(js::to_text).collect()
}

pub fn objects(value: &Value) -> Vec<Object> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().map(object).collect()
}

pub fn env(value: &Value) -> Env {
    object(value)
        .into_iter()
        .map(|(name, v)| (name, text(&v).to_owned()))
        .collect()
}

/// An opened entry of the JavaScript: `{ kind, target, socket, pid }`.
pub fn opened(entry: &Value) -> Opened {
    let mut extras = object(entry);
    extras.shift_remove("kind");
    let target = extras.shift_remove("target").unwrap_or(Value::Null);
    Opened {
        target: object(&target),
        extras,
        ..Opened::default()
    }
}

fn decided(value: &Value) -> Decided {
    let ruled = Decision::Allowed {
        rule: text(&value["rule"]).into(),
        trace: None,
    };
    Decided {
        command: value["command"].as_str().map(str::to_owned),
        prefix: value["prefix"].as_str().map(str::to_owned),
        ..ruled.into()
    }
}

/// Two rules that Node gave up after 100 ms end in time here and do not match (DIFFERENCES.md, `regex(...)` rules).
/// Here the call gets the answer of the other rules; Node's goes back to the check.
pub fn node_ran_out_of_time(target: &Value, command: &Value, mut got: Value) -> Value {
    let allow = "regex((a+)+b)";
    let letters = !text(command).is_empty() && text(command).chars().all(|c| c == 'a');
    if texts(&target["allow"]).iter().any(|rule| rule == allow) && letters && text(command).len() >= 28 {
        assert_eq!(
            (&got["allowed"], text(&got["short"])),
            (&json!(false), "not on allowlist")
        );
        got["reason"] = format!(
            "{}. The rule {allow} took longer than 100 ms on this command, so it was treated as not matching",
            text(&got["reason"])
        )
        .into();
        got["short"] = "regex rule too slow".into();
        return got;
    }
    let block = "regex(cat .*.*.*.*.*.*.*.*.*.*.*.*x)";
    if target["block"] != json!([block]) || text(command) != format!("cat {}", "a".repeat(30)) {
        return got;
    }
    assert!(got["rule"] == "cat *" || got["rule"] == "any", "{got:?}");
    json!({
        "allowed": false,
        "blocked": true,
        "reason": format!(
            "blocked for this target: the rule block[0] {block} took longer than 100 ms on this command, so it counts as matching"
        ),
        "short": "blocked",
    })
}

/// One call of the kind with the arguments of the JavaScript: what that gives, or the message of what it throws.
pub fn call(function: &str, a: &[Value]) -> Result<Value, String> {
    let null = Value::Null;
    let [first, second, third] = [0, 1, 2].map(|i| a.get(i).unwrap_or(&null));
    let target = object(first);
    let or_undefined = |value: Option<Value>| value.unwrap_or_else(answers::undefined);
    Ok(match function {
        "decide" => SshKind.decide(&target, second, &env(third)).to_json(),
        "validate" => {
            let reviewers = object(&third["reviewers"]);
            let mut seen_ports = BTreeSet::new();
            let mut ctx = ValidateCtx {
                reviewers: &reviewers,
                seen_ports: &mut seen_ports,
            };
            SshKind
                .validate(&target, text(second), &mut ctx)
                .map_err(|e| e.0)?
                .into()
        }
        "secrets" => {
            let found = SshKind.secrets(&target);
            let mut out = json!({ "env": found.env, "files": found.files });
            if !found.optional_at_reconnect.is_empty() {
                out["optionalAtReconnect"] = json!(found.optional_at_reconnect);
            }
            assert!(found.users.is_empty());
            out
        }
        "passwordWay" => SshKind.password_way(&target).map_or(Value::Null, Value::from),
        "secretFiles" => json!(SshKind.secret_files(&objects(first))),
        "prepare" => {
            let found = SshKind.prepare(&objects(first), &env(&second["env"]))?;
            // A Map keeps the order of the targets.
            let pairs = objects(first)
                .into_iter()
                .map(|t| json!([t["name"], found[text(&t["name"])]]));
            answers::collection("map", pairs.collect())
        }
        "sshMayAsk" => SshKind.ssh_may_ask(&target).into(),
        "openingMessage" => SshKind.opening_message(&target, None).into(),
        "record" => {
            let ctx = RecordCtx {
                env: &Env::new(),
                selected: &[],
                secret_files: &[],
                reviewed: js::is_truthy(&second["reviewed"]),
            };
            SshKind.record(&opened(first), &ctx).into()
        }
        "sessionFiles" => {
            let list: Vec<Opened> = first.as_array().into_iter().flatten().map(opened).collect();
            let files = SshKind.session_files(&list.iter().collect::<Vec<_>>(), &Env::new());
            files
                .into_iter()
                .map(|file| json!({ "name": file.name, "text": file.text }))
                .collect()
        }
        "downMessage" => SshKind.down_message(&target, text(second), &opened(third)).into(),
        "wordPlaces" => {
            let Some(places) = SshKind.word_places(first) else {
                return Ok(Value::Null);
            };
            let words = places.words.iter();
            let words: Vec<Value> = words
                .map(|w| json!({ "at": w.at, "length": w.length, "kept": w.kept }))
                .collect();
            json!({ "text": places.text, "words": words, "rawKept": places.raw_kept })
        }
        "ruleWarnings" => or_undefined(SshKind.rule_warnings(&target).map(|warnings| json!(warnings))),
        "wordsNotForReview" => SshKind
            .words_not_for_review(&texts(first))
            .map_or(Value::Null, Value::from),
        "command" => {
            let env = env(&third["env"]);
            let ctx = CommandCtx {
                dir: text(&third["dir"]),
                env: &env,
                session: &Object::new(),
                input: &Value::Null,
            };
            let spawn = SshKind.command(&target, &decided(second), &ctx)?;
            assert_eq!(spawn.cwd, None);
            // In the order of `minimalEnv`.
            let mut vars = Object::new();
            let own: Vec<String> = object(&third["env"])
                .keys()
                .filter(|name| name.starts_with("KSPROXY_"))
                .cloned()
                .collect();
            let first = ["PATH", "HOME", "LANG", "LC_ALL", "TMPDIR"].map(str::to_owned);
            for name in first.into_iter().chain(own) {
                if let Some(v) = spawn.env.get(&name) {
                    vars.insert(name, v.clone().into());
                }
            }
            assert_eq!(vars.len(), spawn.env.len(), "a variable that Node does not give");
            let mut options = json!({ "env": vars });
            if let Some(input) = spawn.input {
                options["input"] = String::from_utf8(input).expect("UTF-8").into();
            }
            json!({ "program": spawn.program, "args": spawn.args, "options": options })
        }
        "checkExtra" => json!(SshKind.check_extra(&target, &decided(second))),
        "agentSection" => SshKind.agent_section(&target).into(),
        other => panic!("no such call: {other}"),
    })
}

/// `streamArgs` with the arguments of the JavaScript.
pub fn stream_words(a: &Value) -> Result<Value, String> {
    let jumps = tunnel::jumps_of(&a["jumps"])?;
    Ok(json!(tunnel::stream_args(text(&a["socket"]), &jumps, text(&a["to"]))?))
}

/// `runArgs` with the arguments of the JavaScript. The type of the words rules out what is no list of texts: a list that
/// is none has no words here, and a word that is no text is an empty one.
pub fn run_words(a: &Value) -> Result<Value, String> {
    let jumps = tunnel::jumps_of(&a["jumps"])?;
    let words: Vec<String> = a["words"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|word| text(word).to_owned())
        .collect();
    Ok(json!(tunnel::run_args(text(&a["socket"]), &jumps, &words)?))
}

/// The lines of a file of JSON lines, packed or not.
pub fn lines(file: &Path) -> Vec<Value> {
    let bytes = fs::read(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let mut text = String::new();
    if file.extension().is_some_and(|e| e == "gz") {
        flate2::read::GzDecoder::new(bytes.as_slice())
            .read_to_string(&mut text)
            .expect("a packed file");
    } else {
        text = String::from_utf8(bytes).expect("UTF-8");
    }
    text.lines().map(|line| js::parse(line).expect("JSON")).collect()
}

/// The files of a random test: the small one of tests/random/, or those of the folder that KSPROXY_RANDOM names whose
/// names start with `name`.
pub fn random_files(name: &str) -> Vec<PathBuf> {
    match std::env::var_os("KSPROXY_RANDOM") {
        Some(dir) => {
            let mut found: Vec<PathBuf> = fs::read_dir(dir)
                .expect("the folder")
                .map(|entry| entry.expect("a file").path())
                .filter(|path| path.file_name().is_some_and(|n| n.to_string_lossy().starts_with(name)))
                .collect();
            found.sort();
            found
        }
        None => {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/random");
            vec![dir.join(format!("{name}.jsonl.gz"))]
        }
    }
}

/// Fails with the first of the differences.
pub fn none_differ(count: usize, wrong: &[String]) {
    println!("{count} calls");
    assert!(
        wrong.is_empty(),
        "{} of {count} differ; the first:\n{}",
        wrong.len(),
        wrong.iter().take(5).cloned().collect::<Vec<_>>().join("\n")
    );
}
