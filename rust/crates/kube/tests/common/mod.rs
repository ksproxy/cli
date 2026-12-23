//! One call of the kind or of cluster.js, its arguments as the recorder writes them.

#![allow(dead_code)]

use ksp_base::traits::{CommandCtx, Decided, ForCheckCtx, Kind, Opened, RecordCtx, ValidateCtx};
use ksp_base::{Env, Object, allowlist, answers, js};
use ksp_kube::KubeKind;
use ksp_kube::cluster::{self, ClusterHandle};
use ksp_kube::gate::{self, KubeReach, Options};
use ksp_kube::lock;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;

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

/// The environment of a recorded call; that of the process when none is recorded, as Node takes it.
pub fn env(value: &Value) -> Env {
    if value.is_null() || answers::is_undefined(value) {
        return Env::from_process();
    }
    object(value)
        .into_iter()
        .map(|(name, v)| (name, text(&v).to_owned()))
        .collect()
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

pub fn decide(target: &Value, args: &Value, env: &Env) -> Value {
    KubeKind.decide(&object(target), args, env).to_json()
}

/// The recorded calls that Node gave up on after 100 ms and that may end in time here (DIFFERENCES.md, `regex(...)`
/// rules): Node's answer goes back to the check.
pub fn node_ran_out_of_time(target: &Value, args: &Value, mut got: Value) -> Value {
    // A very long pattern: Node ran out of its 100 ms where Rust, with 400 ms, first ran out of its count.
    let long_rule = target["allow"][0]
        .as_str()
        .is_some_and(|rule| rule.starts_with("regex(aaaaaaaaaa") || rule.starts_with("regex(exec web1(?:a xa"));
    if long_rule && got["short"] == "regex rule too long" {
        let reason = got["reason"].as_str().unwrap_or_default().replace(
            "is too long or too open to name its words on this command",
            "was too slow on this command",
        );
        got["reason"] = reason.into();
        got["short"] = "regex rule too slow".into();
    }
    let slow = "regex(get .*.*.*.*.*.*.*.*.*.*.*.*x)";
    let long = args[1].as_str().is_some_and(|word| word.len() > 50);
    if !long || target["block"] != json!([slow]) || got["rule"] != "any" {
        return got;
    }
    json!({
        "allowed": false,
        "blocked": true,
        "reason": format!("blocked for this target: the rule block[0] {slow} took longer than 100 ms on this command, so it counts as matching"),
        "short": "blocked",
    })
}

/// `hardRefusalDetail(args, manifestRoots, options)`.
pub fn hard_refusal(a: &[Value]) -> Value {
    let none = json!({});
    let options = a.get(2).unwrap_or(&none);
    let words = texts(&a[0]);
    let manifest_roots = a.get(1).filter(|v| v.is_array()).cloned().unwrap_or_else(|| json!([]));
    let file_roots = options.get("fileRoots").cloned().unwrap_or_else(|| json!([]));
    let protected = options.get("protectedList").filter(|v| v.is_array()).map(texts);
    let env = options.get("env").map_or_else(Env::from_process, env);
    let named: Vec<bool> = options
        .get("named")
        .and_then(Value::as_array)
        .map(|list| list.iter().map(js::is_truthy).collect())
        .unwrap_or_default();
    let options_of = Options {
        manifest_roots: &manifest_roots,
        file_roots: &file_roots,
        protected: protected.as_deref(),
        protected_problem: options.get("protectedProblem") == Some(&Value::Bool(true)),
        env: &env,
    };
    let reach = KubeReach::new(&env).expect("the folders of ksproxy");
    let rule = options.get("rule").and_then(Value::as_str);
    let found = gate::hard_refusal(&words, &named, rule, &options_of, &reach);
    found.map_or(Value::Null, |found| {
        let mut out = Object::new();
        out.insert("reason".into(), found.refusal.reason.into());
        out.insert("short".into(), found.refusal.short.into());
        if let Some(needs) = found.refusal.needs {
            out.insert("needs".into(), needs.into());
        }
        if found.never {
            out.insert("never".into(), true.into());
        }
        Value::Object(out)
    })
}

fn ports_of(value: &Value) -> Vec<(String, String)> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .map(|t| (text(&t["name"]).to_owned(), js::to_text(&t["proxyPort"])))
        .collect()
}

/// The value without the fields that the recorder wrote as undefined: JSON has no such value.
fn defined(value: &Value) -> Value {
    match value {
        Value::Array(items) => items.iter().map(defined).collect(),
        Value::Object(object) => object
            .iter()
            .filter(|(_, v)| !answers::is_undefined(v))
            .map(|(key, v)| (key.clone(), defined(v)))
            .collect::<Object>()
            .into(),
        other => other.clone(),
    }
}

/// One recorded call: what the JavaScript gives, or the message of the error it throws. It may change the arguments, as
/// the JavaScript does.
pub fn call(function: &str, a: &mut [Value]) -> Result<Value, String> {
    let first = a.first().map_or(Value::Null, defined);
    let second = a.get(1).map_or(Value::Null, defined);
    let kind = KubeKind;
    Ok(match function {
        "hardRefusalDetail" => hard_refusal(a),
        "hardRefusal" => hard_refusal(a).get("reason").cloned().unwrap_or(Value::Null),
        "rejectPaths" => {
            let block = a.get(1).map(texts).unwrap_or_default();
            lock::reject_paths(&first, &block, &Env::from_process()).into()
        }
        "proxyArgs" => {
            let reject = a.get(2).map_or_else(lock::reject_paths_all, |v| text(v).to_owned());
            json!(cluster::proxy_args(text(&first), &js::to_text(&second), &reject))
        }
        "kubectlArgs" => json!(cluster::kubectl_args(text(&first), text(&second), &texts(&a[2]))),
        "kubeconfigText" => cluster::kubeconfig_text(&ports_of(&first)).into(),
        "default.decide" => decide(&first, &second, &a.get(2).map_or_else(Env::from_process, env)),
        "default.validate" => {
            let reviewers = object(&a[2]["reviewers"]);
            let items = answers::items(&a[2]["seenPorts"], "set").cloned().unwrap_or_default();
            let mut seen_ports: BTreeSet<u16> = items
                .iter()
                .filter_map(|port| port.as_u64().and_then(|p| u16::try_from(p).ok()))
                .collect();
            let order: Vec<Value> = items;
            let mut ctx = ValidateCtx {
                reviewers: &reviewers,
                seen_ports: &mut seen_ports,
            };
            let target = kind.validate(&object(&first), text(&second), &mut ctx);
            // A Set keeps the order in which its items came.
            let mut after = order.clone();
            for port in [
                first.get("proxyPort"),
                first.get("tunnel").and_then(|t| t.get("localPort")),
            ] {
                let new = port
                    .and_then(Value::as_u64)
                    .filter(|p| u16::try_from(*p).is_ok_and(|p| seen_ports.contains(&p)));
                if let Some(port) = new
                    && !after.contains(&json!(port))
                {
                    after.push(json!(port));
                }
            }
            a[2]["seenPorts"] = answers::collection("set", after);
            Value::Object(target.map_err(|e| e.0)?)
        }
        "default.agentSection" => kind.agent_section(&object(&first)).into(),
        "default.ruleWarnings" => json!(kind.rule_warnings(&object(&first)).unwrap_or_default()),
        "default.command" => {
            let ctx_of = &a[2];
            let env = env(&ctx_of["env"]);
            let session = object(&ctx_of["session"]);
            let mut decided: Decided = allowlist::Decision::Allowed {
                rule: String::new(),
                trace: None,
            }
            .into();
            decided.argv = second.get("argv").map(texts);
            let ctx = CommandCtx {
                dir: text(&ctx_of["dir"]),
                env: &env,
                session: &session,
                input: &ctx_of["input"],
            };
            let spawn = kind.command(&object(&first), &decided, &ctx)?;
            // In the order of `minimalEnv`: PATH and the others, those of ksproxy as they came, then the extra ones.
            let mut vars = Object::new();
            let given = object(&ctx_of["env"]);
            let first_ones = ["PATH", "HOME", "LANG", "LC_ALL", "TMPDIR"];
            let own = given
                .keys()
                .filter(|name| name.starts_with("KSPROXY_"))
                .map(String::as_str);
            for name in first_ones
                .into_iter()
                .chain(own)
                .chain(["KUBECONFIG", "KUBERC", "KUBECTL_KUBERC"])
            {
                if let Some(v) = spawn.env.get(name) {
                    vars.insert(name.into(), v.clone().into());
                }
            }
            assert_eq!(vars.len(), spawn.env.len(), "a variable that Node does not give");
            json!({ "program": spawn.program, "args": spawn.args, "options": { "env": vars } })
        }
        "default.downMessage" => kind
            .down_message(&object(&first), text(&second), &opened(&Value::Null))
            .into(),
        "default.openingMessage" => kind.opening_message(&object(&first), None).into(),
        "default.forCheck" => {
            let env = env(&second["env"]);
            let secret_files = texts(&second["secretFiles"]);
            let ctx = ForCheckCtx {
                env: &env,
                secret_files: &secret_files,
                secret_files_problem: second["secretFilesProblem"].as_str(),
                route: None,
            };
            match kind.for_check(&object(&first), &ctx) {
                Ok(target) => json!({ "target": target }),
                Err(refusal) => json!({ "refusal": refusal }),
            }
        }
        "default.freeSample" => {
            let items = answers::items(&first, "set").cloned().unwrap_or_default();
            let taken = items
                .iter()
                .filter_map(|p| p.as_u64().and_then(|p| u16::try_from(p).ok()))
                .collect();
            json!(kind.free_sample(&taken).unwrap_or_default())
        }
        "default.notForReview" => kind.not_for_review(&texts(&first)).map_or(Value::Null, Value::from),
        "default.passwordWay" => kind.password_way(&object(&first)).map_or(Value::Null, Value::Object),
        "default.ports" => json!(kind.ports(&objects(&first)).unwrap_or_default()),
        "default.prepare" => {
            let env = env(&second["env"]);
            kind.prepare(&objects(&first), &env)?;
            answers::collection("map", Vec::new())
        }
        "default.record" => {
            let env = env(&second["env"]);
            let secret_files = texts(&second["secretFiles"]);
            let mut o = opened(&first["target"]);
            o.held = Some(Arc::new(ClusterHandle {
                tunnel: first["handle"]["tunnel"].clone(),
                state: text(&first["handle"]["state"]).to_owned(),
            }));
            if first["secretFilesProblem"] == json!(true) {
                o.extras.insert("secretFilesProblem".into(), true.into());
            }
            let ctx = RecordCtx {
                env: &env,
                selected: &[],
                secret_files: &secret_files,
                reviewed: js::is_truthy(&second["reviewed"]),
            };
            Value::Object(kind.record(&o, &ctx))
        }
        "default.scrubText" => kind.scrub_text(text(&first).to_owned(), &objects(&second)).into(),
        "default.secretFiles" => json!(kind.secret_files(&objects(&first))),
        "default.secrets" => {
            let secrets = kind.secrets(&object(&first));
            let mut out = json!({ "env": secrets.env, "files": secrets.files });
            if !secrets.optional_at_reconnect.is_empty() {
                out["optionalAtReconnect"] = json!(secrets.optional_at_reconnect);
            }
            out
        }
        "default.sessionFiles" => {
            let list: Vec<Opened> = first
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .map(|o| opened(&o["target"]))
                .collect();
            let refs: Vec<&Opened> = list.iter().collect();
            let files = kind.session_files(&refs, &env(&second["env"]));
            files
                .into_iter()
                .map(|f| json!({ "name": f.name, "text": f.text }))
                .collect()
        }
        "default.sshMayAsk" => kind.ssh_may_ask(&object(&first)).into(),
        "default.wordPlaces" => {
            let places = kind.word_places(&first);
            places.map_or(Value::Null, |places| {
                let words: Vec<Value> = places
                    .words
                    .iter()
                    .map(|w| json!({ "at": w.at, "length": w.length, "kept": w.kept }))
                    .collect();
                json!({ "text": places.text, "words": words, "rawKept": places.raw_kept })
            })
        }
        other => panic!("no such call: {other}"),
    })
}
