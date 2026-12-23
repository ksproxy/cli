//! The kind itself (src/kinds/kubernetes/index.js).

use crate::cluster::{self, ClusterHandle};
use crate::gate::{self, KubeReach, Options, words_of};
use crate::lock::{block_rule_warnings, lock_warnings};
use ksp_base::allowlist::{self, Allow, Decision, Refused, Trace};
use ksp_base::block::{self, block_warnings};
use ksp_base::checks::{self, Checked, InventoryError};
use ksp_base::traits::{
    Boxed, CheckCtx, Checkup, CloseLimit, CommandCtx, Decided, Detail, ForCheckCtx, Kind, Names, OpenCtx, OpenFailed,
    Opened, PasswordLogin, PlaceFile, RecordCtx, Secrets, SessionFile, Spawn, Stop, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, exec, js, local_folder, login_texts, paths, refs, shared, spans};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

const KUBE_KEYS: [&str; 10] = [
    "name",
    "kubeconfig",
    "proxyPort",
    "tunnel",
    "manifestRoots",
    "description",
    "allow",
    "block",
    "review",
    "credentials",
];

const NAMES: Names = Names {
    key: "kubernetes",
    flag: Some("kube"),
    label: "kube",
    word: "kube",
    noun: "cluster",
    count_noun: "cluster(s)",
};

const TOOL: Tool = Tool {
    name: "kubectl",
    name_key: "cluster",
    detail_key: "args",
    detail: Detail::Words,
};

/// The kind `kubernetes`.
pub struct KubeKind;

fn get<'a>(target: &'a Object, key: &str) -> &'a Value {
    target.get(key).unwrap_or(&Value::Null)
}

fn text(target: &Object, key: &str) -> String {
    target.get(key).map_or_else(|| "undefined".to_owned(), js::to_text)
}

/// The texts of a list, as `join` of JavaScript writes its items.
fn joined(value: &Value) -> String {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    let items: Vec<String> = list
        .iter()
        .map(|v| match v {
            Value::Null => String::new(),
            v => js::to_text(v),
        })
        .collect();
    items.join(", ")
}

fn strings(value: &Value) -> Vec<String> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// A list of the target, or an empty one when it has none.
fn list_or_empty(value: &Value) -> Value {
    if value.is_null() { json!([]) } else { value.clone() }
}

fn refused(reason: impl Into<String>, short: impl Into<String>, trace: Option<Trace>) -> Decision {
    Decision::Refused(Refused {
        reason: reason.into(),
        short: short.into(),
        unmatched: false,
        blocked: false,
        needs: None,
        trace,
    })
}

/// The decision of a call: the shape of the arguments, the block list, then the rules with the gate for the words that
/// each names.
fn decide_words(target: &Object, input: &Value, env: &Env) -> (Decision, Option<Vec<String>>) {
    let words = match words_of(input) {
        Ok(words) => words,
        Err(refusal) => {
            let trace = allowlist::trace_when_marking(|| Trace::new("reader", None, Vec::new()));
            return (refused(refusal.reason, refusal.short, trace), None);
        }
    };
    let thrown = |problem: String| (refused(problem.clone(), problem, None), None);
    // Where the JavaScript throws on a target that was edited, the call is refused.
    let block = match block::read_block(target.get("block")) {
        Ok(block) => block,
        Err(problem) => return thrown(problem),
    };
    if let Some(blocked) = block::block_refusal(&words, &block) {
        return (blocked, None);
    }
    let reach = match KubeReach::new(env) {
        Ok(reach) => reach,
        Err(problem) => return thrown(problem),
    };
    let allow = match Allow::read(get(target, "allow")) {
        Ok(allow) => allow,
        Err(problem) => return thrown(problem),
    };
    let manifest_roots = list_or_empty(get(target, "manifestRoots"));
    let file_roots = list_or_empty(get(target, "fileRoots"));
    let protected = get(target, "protected")
        .is_array()
        .then(|| strings(get(target, "protected")));
    let options = Options {
        manifest_roots: &manifest_roots,
        file_roots: &file_roots,
        protected: protected.as_deref(),
        protected_problem: get(target, "protectedProblem") == &Value::Bool(true),
        env,
    };
    let decision = allowlist::decide_named(&words, &allow, |args, named, rule| {
        gate::hard_refusal(args, named, rule, &options, &reach).map(|gate| gate.refusal)
    });
    let unmatched = matches!(&decision, Decision::Refused(refused) if refused.unmatched);
    (decision, unmatched.then_some(words))
}

/// The fields that a target with fileRoots adds to its record.
fn files_of(target: &Object, secret_files: &[String], env: &Env, unknown: bool, into: &mut Object) {
    let Some(roots) = target.get("fileRoots") else { return };
    into.insert("fileRoots".into(), roots.clone());
    let protected = local_folder::session_protected(secret_files, env).unwrap_or_else(|_| vec!["/".into()]);
    into.insert("protected".into(), json!(protected));
    if unknown {
        into.insert("protectedProblem".into(), true.into());
    }
}

/// The rules of the target, when they can be read.
fn lists(target: &Object) -> (Option<Allow>, Vec<String>) {
    let allow = Allow::read(get(target, "allow")).ok();
    let block = block::read_block(target.get("block")).unwrap_or_default();
    (allow, block)
}

/// The word rules that can never allow anything: the gate refuses the simplest command of the rule, by a refusal that
/// no rule lifts.
fn never_warnings(target: &Object, env: &Env) -> Vec<String> {
    let Some(rules) = get(target, "allow").as_array() else {
        return Vec::new();
    };
    let manifest_roots = list_or_empty(get(target, "manifestRoots"));
    let file_roots = list_or_empty(get(target, "fileRoots"));
    let options = Options {
        manifest_roots: &manifest_roots,
        file_roots: &file_roots,
        protected: None,
        protected_problem: false,
        env,
    };
    let Ok(reach) = KubeReach::new(env) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, rule) in rules.iter().enumerate() {
        let Some(rule) = rule.as_str() else { continue };
        let Some(words) = allowlist::rule_sample(rule, "x").filter(|words| !words.is_empty()) else {
            continue;
        };
        let named = allowlist::match_named(&words, rule, 0).unwrap_or_default();
        let found = gate::hard_refusal(&words, &named, Some(rule), &options, &reach);
        if let Some(gate) = found.filter(|gate| gate.never) {
            out.push(format!(
                "allow[{i}]: this rule never allows anything: {}",
                gate.refusal.reason
            ));
        }
    }
    out
}

fn rule_warnings_of(target: &Object, env: &Env) -> Vec<String> {
    let (allow, block) = lists(target);
    // The slow block rules are warned about also where the allow list cannot be read.
    let none = Allow::Rules(Vec::new());
    let blocked = block_warnings(allow.as_ref().unwrap_or(&none), &block);
    let slow = |warning: &&String| warning.starts_with("block[");
    let mut out: Vec<String> = blocked.iter().filter(slow).cloned().collect();
    out.extend(block_rule_warnings(&block));
    if let Some(allow) = &allow {
        out.extend(allowlist::allow_warnings(allow));
        out.extend(allowlist::field_warnings(allow, |words, rule, _| {
            let mut alone = target.clone();
            alone.insert("block".into(), json!([]));
            alone.insert("allow".into(), json!([rule]));
            decide_words(&alone, &json!(words), env).0
        }));
    }
    out.extend(never_warnings(target, env));
    out.extend(lock_warnings(get(target, "allow"), &block, env));
    out.extend(blocked.iter().filter(|warning| !slow(warning)).cloned());
    out
}

fn down_text(name: &str, state: &str) -> String {
    match state {
        "auth" => "token rejected by the cluster".to_owned(),
        "fail" => format!("cluster did not answer, see kube-{name}.log"),
        _ => "proxy is not answering".to_owned(),
    }
}

fn handle_of(opened: &Opened) -> Option<&ClusterHandle> {
    opened
        .held
        .as_ref()
        .and_then(|held| held.downcast_ref::<ClusterHandle>())
}

/// The private file of the value of a source, written for the program that reads it.
async fn placed(
    ctx: &OpenCtx<'_>,
    name: &str,
    key: &str,
    value: &str,
    stop: Option<Stop>,
) -> Result<String, OpenFailed> {
    let file = PlaceFile {
        target: name,
        key,
        value,
        secrets: ctx.secrets,
        stop,
    };
    Ok(ctx.files.place(file).await?)
}

/// `open` of the kind. A kubeconfig and a key from a source are written to private files first; a tunnel with
/// `passwordEnv` logs in through one login of the helper; with an identity file it can open with the key alone when the
/// value was not found.
async fn open_target(t: &Object, ctx: OpenCtx<'_>) -> Result<Opened, OpenFailed> {
    let name = text(t, "name");
    let mut target = t.clone();
    let kubeconfig = get(t, "kubeconfig");
    if refs::is_secret_ref(kubeconfig) {
        let value = js::to_text(kubeconfig);
        let path = placed(&ctx, &name, "kubeconfig", &value, Some(ctx.stop.clone())).await?;
        target.insert("kubeconfig".into(), path.into());
    }
    let tunnel = get(t, "tunnel");
    if let Some(key) = tunnel.get("identityFile").filter(|key| refs::is_secret_ref(key)) {
        let path = placed(&ctx, &name, "tunnel.identityFile", &js::to_text(key), None).await?;
        if let Some(Value::Object(tunnel)) = target.get_mut("tunnel") {
            tunnel.insert("identityFile".into(), path.into());
        }
    }
    let secret = tunnel.get("passwordEnv").and_then(Value::as_str);
    let missing = secret.and_then(|name| ctx.missing_secrets?.get(name));
    let mut way = tunnel.as_object().cloned().unwrap_or_default();
    way.insert("name".into(), name.clone().into());
    let password = match (secret, ctx.askpass, missing) {
        (Some(secret), Some(askpass), None) => Some(PasswordLogin {
            askpass,
            way: &way,
            value: ctx.secrets.get(secret).map_or("", String::as_str),
            reconnect: ctx.reconnect,
        }),
        _ => None,
    };
    let saved = password.is_some();
    // At a reconnect, and with the key alone, the stop goes to the ssh of the tunnel, which cannot ask a question.
    let alone = (ctx.reconnect || missing.is_some()) && !saved;
    let files = ctx.files.clone();
    let opening = cluster::Opening {
        target: &target,
        session_dir: ctx.session_dir,
        ssh: ctx.ssh.clone(),
        stop: (alone || saved).then(|| ctx.stop.clone()),
        batch: alone,
        group: ctx.in_screen,
        screen_stop: ctx.in_screen.then(|| ctx.stop.clone()),
        run_stop: Some(ctx.stop.clone()),
        password,
        hide: Arc::new(move |text: &str| files.hide(text)),
    };
    let opened = cluster::open_cluster(opening, ctx.env)
        .await
        .map_err(|failed| match missing {
            Some(missing) => OpenFailed::from(login_texts::key_alone_text(&failed.error, missing)),
            None => failed,
        })?;
    let state = opened.handle.state.clone();
    let mut extras = Object::new();
    if ctx.secret_files_problem.is_some_and(|problem| !problem.is_empty()) {
        extras.insert("secretFilesProblem".into(), true.into());
    }
    let notes = secret
        .filter(|_| !opened.unused_secrets.is_empty())
        .map(login_texts::not_needed);
    Ok(Opened {
        target: t.clone(),
        extras,
        warn: (state != "up").then(|| down_text(&name, &state)),
        notes: notes.into_iter().collect(),
        unused_secrets: opened.unused_secrets,
        held: Some(Arc::new(opened.handle)),
        tunnel: None,
    })
}

fn sample_entry() -> Object {
    let entry = json!({
        "name": "lab",
        "kubeconfig": "~/.kube/lab-agent.yaml",
        "proxyPort": 8001,
        "tunnel": { "host": "bastion.example.com", "localPort": 16443, "remote": "127.0.0.1:6443" },
        "manifestRoots": ["~/projects/lab/manifests"],
        "description": "lab cluster",
        "allow": ["get ...", "describe ...", "logs ...", "rollout status ...", "apply -f *"],
    });
    entry.as_object().cloned().unwrap_or_default()
}

/// The first port from `port` upward that `used` does not hold; it is added to `used`.
fn next_free(port: u16, used: &mut BTreeSet<u16>) -> u16 {
    let mut next = port;
    while used.contains(&next) && next < u16::MAX {
        next += 1;
    }
    used.insert(next);
    next
}

/// `scrubText` for one port: `(?:127\.0\.0\.1|localhost):PORT(?!\d)` to `<proxy>`.
fn without_port(text: &str, port: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let starts = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    while let Some(c) = rest.chars().next() {
        let found = starts.iter().find_map(|start| {
            rest.strip_prefix(start.as_str())
                .filter(|after| !after.starts_with(|c: char| c.is_ascii_digit()))
        });
        match found {
            Some(after) => {
                out.push_str("<proxy>");
                rest = after;
            }
            None => {
                out.push(c);
                rest = rest.get(c.len_utf8()..).unwrap_or_default();
            }
        }
    }
    out
}

impl Kind for KubeKind {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn definition(&self) -> Value {
        json!({
            "name": "kubectl",
            "description": "Run kubectl against an open Kubernetes cluster. The arguments are checked against that cluster's allowlist.",
            "inputSchema": {
                "type": "object",
                "required": ["cluster", "args"],
                "additionalProperties": false,
                "properties": {
                    "cluster": { "type": "string", "description": "Target name from list_targets" },
                    "args": {
                        "type": "array",
                        "items": { "type": "string" },
                        "minItems": 1,
                        "description": "kubectl arguments, verb first, one array element per argument, e.g. [\"get\",\"pods\",\"-n\",\"web\"]",
                    },
                    "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 600, "default": 60 },
                },
            },
        })
    }

    fn tool_bullet(&self) -> &'static str {
        "- `kubectl { cluster, args, timeout_seconds? }` - run kubectl against a cluster."
    }

    fn sample(&self) -> Vec<Object> {
        vec![sample_entry()]
    }

    fn free_sample(&self, taken: &BTreeSet<u16>) -> Option<Vec<Object>> {
        let mut used = taken.clone();
        let mut entry = sample_entry();
        entry.insert("proxyPort".into(), next_free(8001, &mut used).into());
        if let Some(Value::Object(tunnel)) = entry.get_mut("tunnel") {
            tunnel.insert("localPort".into(), next_free(16443, &mut used).into());
        }
        Some(vec![entry])
    }

    fn ports(&self, entries: &[Object]) -> Option<Vec<i64>> {
        let of = |entry: &Object| {
            let tunnel = get(entry, "tunnel").get("localPort");
            [entry.get("proxyPort"), tunnel].map(|port| port.and_then(Value::as_i64))
        };
        Some(entries.iter().flat_map(of).flatten().collect())
    }

    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        checks::check_keys(entry, &KUBE_KEYS, place)?;
        // The proxy port first, so that a tunnel port that is the same is refused at the tunnel.
        let port = entry.get("proxyPort").unwrap_or(&Value::Null);
        checks::check_port(port, &format!("{place}: proxyPort"), ctx.seen_ports)?;
        let connection = checks::kube_connection(entry, place, ctx.seen_ports)?;
        let mut manifest_roots = Vec::new();
        if let Some(roots) = entry.get("manifestRoots") {
            let Some(roots) = roots.as_array() else {
                return Err(InventoryError(format!("{place}: manifestRoots: must be an array")));
            };
            for (j, root) in roots.iter().enumerate() {
                manifest_roots.push(checks::absolute_path(root, &format!("{place}: manifestRoots[{j}]"))?);
            }
        }
        let allow = checks::check_allow(entry, place, true, false)?;
        let block = checks::check_block(entry, place)?;
        let review = checks::check_review(entry, place, ctx.reviewers, &allow, false)?;
        let mut target = Object::new();
        target.insert("kind".into(), "kubernetes".into());
        target.insert("name".into(), get(entry, "name").clone());
        target.insert("kubeconfig".into(), get(&connection, "kubeconfig").clone());
        target.insert("proxyPort".into(), port.clone());
        target.insert("tunnel".into(), get(&connection, "tunnel").clone());
        target.insert("manifestRoots".into(), json!(manifest_roots));
        let description = entry.get("description").filter(|d| !d.is_null());
        target.insert("description".into(), description.cloned().unwrap_or_else(|| "".into()));
        let allow = match allow {
            Allow::Any => json!("any"),
            Allow::Rules(rules) => json!(rules),
        };
        target.insert("allow".into(), allow);
        target.insert("block".into(), json!(block));
        target.extend(review);
        Ok(target)
    }

    fn secret_files(&self, entries: &[Object]) -> Vec<String> {
        let of = |k: &Object| {
            let tunnel = get(k, "tunnel");
            let named = [k.get("kubeconfig"), tunnel.get("identityFile")];
            let mut files: Vec<String> = named
                .into_iter()
                .filter_map(|file| file.and_then(Value::as_str).map(str::to_owned))
                .collect();
            files.extend(checks::known_hosts_files(tunnel.get("options").unwrap_or(&Value::Null)));
            files
        };
        entries.iter().flat_map(of).collect()
    }

    fn reap_stale<'a>(&'a self, socket_dir: &'a str, _env: &'a Env) -> Boxed<'a, Vec<String>> {
        Box::pin(async move {
            let reaped = cluster::reap_stale_proxies(socket_dir, None, Duration::from_millis(2000)).await;
            if reaped > 0 {
                vec![format!("closed {reaped} proxy process(es) left by an earlier run")]
            } else {
                Vec::new()
            }
        })
    }

    fn prepare(&self, targets: &[Object], env: &Env) -> Result<BTreeMap<String, Value>, String> {
        // Only checks the length of the tunnel socket path; the open builds it again.
        for target in targets {
            if js::is_truthy(get(target, "tunnel")) {
                paths::socket_path("tun", &text(target, "name"), env)?;
            }
        }
        Ok(BTreeMap::new())
    }

    fn opening_message(&self, target: &Object, _extra_ca_bundle: Option<&str>) -> String {
        format!("port {}", text(target, "proxyPort"))
    }

    fn password_way(&self, target: &Object) -> Option<Object> {
        let tunnel = get(target, "tunnel").as_object()?;
        tunnel.get("passwordEnv")?;
        let mut way = tunnel.clone();
        way.insert("name".into(), get(target, "name").clone());
        Some(way)
    }

    fn ssh_may_ask(&self, target: &Object) -> bool {
        !get(target, "tunnel").is_null()
    }

    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(open_target(target, ctx))
    }

    fn close<'a>(&'a self, opened: &'a Opened, _env: &'a Env) -> Boxed<'a, ()> {
        Box::pin(async move {
            if let Some(handle) = handle_of(opened) {
                handle.close(cluster::GRACE, cluster::KILL).await;
            }
        })
    }

    fn on_close_timeout(&self, opened: &Opened) {
        if let Some(handle) = handle_of(opened) {
            handle.kill();
        }
    }

    fn close_limit(&self) -> Option<CloseLimit> {
        Some(CloseLimit {
            name: "kubeCloseMs",
            limit: Duration::from_millis(20_000),
        })
    }

    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        let target = &opened.target;
        let handle = opened
            .held
            .as_ref()
            .and_then(|held| held.downcast_ref::<ClusterHandle>());
        let mut out = Object::new();
        out.insert("kind".into(), "kubernetes".into());
        for key in ["name", "description", "allow"] {
            out.extend(target.get(key).map(|v| (key.to_owned(), v.clone())));
        }
        let block = get(target, "block");
        let blocks = block
            .as_array()
            .map_or_else(|| block.as_str().map_or(0, js::len), Vec::len);
        if blocks > 0 {
            out.insert("block".into(), block.clone());
        }
        for key in ["proxyPort", "manifestRoots"] {
            out.extend(target.get(key).map(|v| (key.to_owned(), v.clone())));
        }
        let unknown = opened.extras.get("secretFilesProblem") == Some(&Value::Bool(true));
        files_of(target, ctx.secret_files, ctx.env, unknown, &mut out);
        if let Some(handle) = handle {
            out.insert("tunnel".into(), handle.tunnel.clone());
            out.insert("state".into(), handle.state.clone().into());
        }
        if ctx.reviewed {
            out.insert("review".into(), true.into());
        }
        out
    }

    fn session_files(&self, opened: &[&Opened], _env: &Env) -> Vec<SessionFile> {
        let targets: Vec<(String, String)> = opened
            .iter()
            .map(|o| (text(&o.target, "name"), text(&o.target, "proxyPort")))
            .collect();
        vec![SessionFile {
            name: "kubeconfig".into(),
            text: cluster::kubeconfig_text(&targets),
        }]
    }

    fn state<'a>(&'a self, session_target: &'a Object, _env: &'a Env) -> Boxed<'a, String> {
        Box::pin(async move {
            let port = get(session_target, "proxyPort")
                .as_u64()
                .and_then(|p| u16::try_from(p).ok());
            let up = match port {
                Some(port) => cluster::port_listening(port, Duration::from_millis(500)).await,
                None => false,
            };
            if up {
                text(session_target, "state")
            } else {
                "down".to_owned()
            }
        })
    }

    fn down_message(&self, session_target: &Object, state: &str, _opened: &Opened) -> String {
        down_text(&text(session_target, "name"), state)
    }

    fn back_message(&self) -> &'static str {
        "connection is back"
    }

    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        let port = get(&ctx.opened.target, "proxyPort")
            .as_u64()
            .and_then(|p| u16::try_from(p).ok());
        Box::pin(async move {
            // A target without a port has no proxy to ask: port 0 takes no connection.
            cluster::version_check(port.unwrap_or_default(), ctx.time_limit, Some(ctx.stop)).await
        })
    }

    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        let (decision, argv) = decide_words(target, input, env);
        let mut decided = Decided::from(decision);
        decided.argv = argv;
        decided
    }

    fn command(&self, session_target: &Object, decided: &Decided, ctx: &CommandCtx<'_>) -> Result<Spawn, String> {
        let file = js::path::join(&[ctx.dir, "kubeconfig"]);
        let words = match &decided.argv {
            Some(argv) => argv.clone(),
            None => words_of(ctx.input).map_err(|refusal| refusal.reason)?,
        };
        let extra = Env::from_iter(
            [
                ("KUBECONFIG", file.as_str()),
                ("KUBERC", "off"),
                ("KUBECTL_KUBERC", "false"),
            ]
            .map(|(name, value)| (name.to_owned(), value.to_owned())),
        );
        Ok(Spawn {
            program: paths::kubectl_bin(ctx.env),
            args: cluster::kubectl_args(&file, &text(session_target, "name"), &words),
            env: exec::minimal_env(ctx.env, &extra, true),
            cwd: None,
            input: None,
        })
    }

    fn not_for_review(&self, argv: &[String]) -> Option<String> {
        let verb = argv.first().map_or("undefined", String::as_str);
        (!gate::reads(verb)).then(|| format!("only read verbs are reviewed, and {verb} is not one"))
    }

    fn scrub_text(&self, text: String, session_targets: &[Object]) -> String {
        session_targets.iter().fold(text, |out, target| {
            match get(target, "proxyPort").as_f64().filter(|p| p.fract() == 0.0) {
                Some(port) => without_port(&out, &js::number_text(port)),
                None => out,
            }
        })
    }

    fn for_check(&self, target: &Object, ctx: &ForCheckCtx<'_>) -> Result<Object, String> {
        let mut out = target.clone();
        let unknown = ctx.secret_files_problem.is_some_and(|p| !p.is_empty());
        files_of(target, ctx.secret_files, ctx.env, unknown, &mut out);
        Ok(out)
    }

    fn check_input(&self, words: &[String]) -> Value {
        words.into()
    }

    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        Some(rule_warnings_of(target, &Env::from_process()))
    }

    fn has_word_places(&self) -> bool {
        true
    }

    fn word_places(&self, input: &Value) -> Option<spans::Places> {
        let words = input.as_array()?.iter();
        let words: Vec<String> = words.map(|w| w.as_str().map(str::to_owned)).collect::<Option<_>>()?;
        Some(spans::args_places(&words))
    }

    fn agent_section(&self, session_target: &Object) -> String {
        let name = text(session_target, "name");
        let description = get(session_target, "description");
        let shown = if js::is_truthy(description) {
            format!(" - {}", js::to_text(description))
        } else {
            String::new()
        };
        let (allow, block) = lists(session_target);
        let allow = allowlist::describe_allow(&allow.unwrap_or(Allow::Rules(Vec::new())));
        let mut lines = vec![
            format!("### Kubernetes cluster `{name}`{shown}"),
            String::new(),
            format!("- Tool: `kubectl` with `cluster: \"{name}\"`"),
            format!("- Allowed commands: {allow}"),
        ];
        if !block.is_empty() {
            lines.push(format!(
                "- Blocked commands: {} (refused whatever is allowed, and never sent to a reviewer)",
                block::describe_block(&block)
            ));
        }
        lines.extend([
            "- Pass `args` as an array with the verb first, one element per argument, for example `[\"get\",\"pods\",\"-n\",\"web\"]`.".to_owned(),
            "- Write short flags separately (`-o json`, not `-ojson`).".to_owned(),
            "- kubectl takes the verb first and only a fixed set of flags; any other verb or flag is refused unless a rule of this cluster writes it; no rule opens `config`, `--kubeconfig`, `--context`, `--cluster`, `--user`, `--server`, `-s` or `--proxy-url`. Output formats are `json`, `yaml`, `wide`, `name`, `jsonpath=...`, `jsonpath-as-json=...` and `custom-columns=...`.".to_owned(),
        ]);
        let manifest = get(session_target, "manifestRoots");
        if manifest.as_array().is_some_and(|roots| !roots.is_empty()) {
            lines.push(format!(
                "- `-f` and `--patch-file` each take one regular file (not a directory) inside: {}",
                joined(manifest)
            ));
        } else {
            lines.push(
                "- File flags (`-f`, `--patch-file`) are refused: this cluster has no manifest folders configured."
                    .into(),
            );
        }
        let files = get(session_target, "fileRoots");
        if files.as_array().is_some_and(|roots| !roots.is_empty()) {
            lines.push(format!(
                "- `--from-file` (only with `create configmap`, unless a rule writes `--from-file`) takes the absolute path of one file, or of one folder for the regular files directly in it, inside: {}",
                joined(files)
            ));
        } else {
            lines.push("- `--from-file` is refused: this cluster has no file folders configured.".into());
        }
        if get(session_target, "state") != &Value::from("up") {
            let state = text(session_target, "state");
            lines.push(format!(
                "- Connection state is `{state}`: calls may fail until the user fixes it."
            ));
        }
        if get(session_target, "review") == &Value::Bool(true) {
            lines.push(shared::REVIEWED.to_owned());
        }
        lines.join("\n")
    }

    fn cut_hint(&self) -> Option<&'static str> {
        Some("logs --tail=200 or --since=10m, -l to select, -o name")
    }

    fn secrets(&self, target: &Object) -> Secrets {
        let tunnel = get(target, "tunnel");
        let files = [target.get("kubeconfig"), tunnel.get("identityFile")];
        let mut env: Vec<String> = files
            .into_iter()
            .flatten()
            .filter(|value| refs::is_secret_ref(value))
            .filter_map(|value| value.as_str().map(str::to_owned))
            .collect();
        let mut optional = Vec::new();
        if let Some(name) = tunnel.get("passwordEnv").and_then(Value::as_str) {
            env.push(name.to_owned());
            if tunnel.get("identityFile").is_some() {
                optional.push(name.to_owned());
            }
        }
        Secrets {
            env,
            files: Vec::new(),
            users: Vec::new(),
            optional_at_reconnect: optional,
        }
    }
}
