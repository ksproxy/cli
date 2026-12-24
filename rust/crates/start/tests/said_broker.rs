//! test/broker-start.test.js: a brokered kind, whose calls are decided and carried out inside start, which holds the
//! secret. The kind is the test vault of test/fixtures/kind-brokered.js.
//!
//! Not here: "the fixture is a brokered kind that meets the contract" (the trait is the contract), the call of `odd`
//! (a result of the wrong types cannot be made), the `fatal` way of stopping (a fatal error is a panic in Rust, which is
//! no event of the process), "a stop that arrives while the call service starts" (no test can act at that moment from
//! outside), the second way of a service that cannot start, the count of listeners, and `ksproxy status` of a call
//! socket that is gone, which is of the part commands.

#[path = "support/fake.rs"]
mod fake;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ksp_base::allowlist::{Allow, decide, tokenize_ssh_command};
use ksp_base::checks::{Checked, check_allow, check_review};
use ksp_base::traits::{
    Boxed, CallCtx, CallOptions, CheckCtx, Decided, Detail, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, Performed,
    RecordCtx, Secrets, SessionLink, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, js, paths};
use ksp_start::signals::Signal;
use ksp_start::start::{Host, StartOptions};
use ksp_start::targets::Named;
use serde_json::{Value, json};

use said_support::*;
use session::{Running, World};

const TOKEN: &str = "tok-S3CR3T-9f1e7c2a-unmistakable";
const TOKEN_VAR: &str = "VAULT_TEST_TOKEN";
const FILE_TOKEN: &str = "file-S3CR3T-4b8d-unmistakable";
const POLICY: &str = "read only please";
const MODEL_REASON: &str = "MODEL-REASON-77";
const ALLOW: [&str; 12] = [
    "read *", "boom", "odd", "fail ...", "hang", "stuck", "flood", "ctl", "envkeys", "where", "cut", "crash",
];

fn not_listed() -> String {
    format!("not on the allowlist for this target. Allowed: {}", ALLOW.join("; "))
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the test steers and reads back. It never holds a secret value.
#[derive(Default)]
struct Control {
    probe: Mutex<String>,
    probes: Mutex<Vec<(String, bool)>>,
    opened: Mutex<Vec<(String, Vec<String>)>>,
    aborted: AtomicUsize,
    /// The hidden forms of a target: the first three characters of its token.
    forms: AtomicBool,
}

struct Vault(Arc<Control>);

fn text(object: &Object, key: &str) -> String {
    object.get(key).map(js::to_text).unwrap_or_default()
}

fn secret_names(target: &Object) -> Secrets {
    Secrets {
        env: vec![text(target, "tokenEnv")],
        files: target.get("tokenFile").map(js::to_text).into_iter().collect(),
        ..Secrets::default()
    }
}

impl Kind for Vault {
    fn names(&self) -> &'static Names {
        &Names {
            key: "vault",
            flag: Some("vault"),
            label: "vlt",
            word: "vault",
            noun: "vault target",
            count_noun: "vault target(s)",
        }
    }
    fn tool(&self) -> &'static Tool {
        &Tool {
            name: "vault_read",
            name_key: "target",
            detail_key: "command",
            detail: Detail::Text,
        }
    }
    fn definition(&self) -> Value {
        json!({"name": "vault_read", "description": "Read from a test vault.", "inputSchema": {"type": "object",
            "required": ["target", "command"], "additionalProperties": false, "properties": {
            "target": {"type": "string"}, "command": {"type": "string"},
            "timeout_seconds": {"type": "integer", "minimum": 1, "maximum": 600, "default": 60}}}})
    }
    fn tool_bullet(&self) -> &'static str {
        "- read from a test vault."
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        let mut target = entry.clone();
        target.insert("kind".into(), "vault".into());
        target.entry("description").or_insert_with(|| "".into());
        let allow = check_allow(entry, place, true, false)?;
        target.extend(check_review(entry, place, ctx.reviewers, &allow, false)?);
        Ok(target)
    }
    fn secrets(&self, target: &Object) -> Secrets {
        secret_names(target)
    }
    fn secret_files(&self, entries: &[Object]) -> Vec<String> {
        entries
            .iter()
            .filter_map(|t| t.get("tokenFile").map(js::to_text))
            .collect()
    }
    fn opening_message(&self, target: &Object, _: Option<&str>) -> String {
        format!("token from {}", text(target, "tokenEnv"))
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            let names = ctx.secrets.keys().cloned().collect();
            lock(&self.0.opened).push((text(target, "name"), names));
            Ok(Opened {
                target: target.clone(),
                ..Opened::default()
            })
        })
    }
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        let mut record = Object::new();
        record.insert("kind".into(), "vault".into());
        for key in ["name", "description", "allow", "tokenEnv", "tokenFile"] {
            if let Some(value) = opened.target.get(key) {
                record.insert(key.into(), value.clone());
            }
        }
        record.insert("state".into(), "up".into());
        if ctx.reviewed {
            record.insert("review".into(), true.into());
        }
        record
    }
    fn down_message(&self, _: &Object, _: &str, _: &Opened) -> String {
        "vault is not answering".to_owned()
    }
    fn back_message(&self) -> &'static str {
        "vault is back"
    }
    fn brokered(&self) -> bool {
        true
    }
    fn decide(&self, target: &Object, input: &Value, _: &Env) -> Decided {
        let words = match tokenize_ssh_command(&js::to_text(input)) {
            Ok(words) => words,
            Err(error) => return error.into(),
        };
        assert!(
            words.first().map(String::as_str) != Some("crash"),
            "decide broke at /secret/path"
        );
        let allow = target.get("allow").map(Allow::read).and_then(Result::ok);
        let ruled = decide(&words, &allow.unwrap_or_else(|| Allow::Rules(Vec::new())));
        Decided {
            argv: Some(words),
            ..ruled.into()
        }
    }
    fn hidden_forms(&self, target: &Object, secrets: &Env) -> Vec<String> {
        if !self.0.forms.load(Ordering::SeqCst) {
            return Vec::new();
        }
        let token = secrets
            .get(&text(target, "tokenEnv"))
            .map(String::as_str)
            .unwrap_or_default();
        vec![token.chars().take(3).collect()]
    }
    fn perform<'a>(
        &'a self,
        target: &'a Object,
        decided: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        Box::pin(async move {
            let token = ctx
                .secrets
                .get(&text(target, "tokenEnv"))
                .map_or(0, |v| v.chars().count());
            let file = target.get("tokenFile").map(js::to_text);
            let note = file
                .and_then(|file| ctx.secrets.get(&file))
                .map_or_else(String::new, |held| {
                    format!(" and a file of {} characters", held.chars().count())
                });
            let words = decided.argv.clone().unwrap_or_default();
            let out = |stdout: String| Performed {
                exit_code: Some(0),
                stdout,
                ..Performed::default()
            };
            Ok(match words.first().map(String::as_str).unwrap_or_default() {
                "boom" => return Err(format!("failed with the token at /secret/path, {token}")),
                "fail" => Performed {
                    exit_code: Some(3),
                    stderr: format!("no such key {}\n", words[1..].join(" ")),
                    ..Performed::default()
                },
                "hang" => {
                    let mut stop = ctx.stop.clone();
                    stop.wait_for(|stop| *stop).await.ok();
                    self.0.aborted.fetch_add(1, Ordering::SeqCst);
                    Performed {
                        stdout: format!("partial after {} ms\n", ctx.time_limit.as_millis()),
                        timed_out: true,
                        ..Performed::default()
                    }
                }
                "stuck" => std::future::pending().await,
                "flood" => out("f".repeat(ctx.max_bytes + 100)),
                "ctl" => out("\u{1}".repeat(ctx.max_bytes)),
                "envkeys" => {
                    let mut keys: Vec<&str> = ctx.env.keys().map(String::as_str).collect();
                    keys.sort_unstable();
                    out(format!("{}\n", keys.join("\n")))
                }
                "where" => out(format!(
                    "state in {}/x\n",
                    ctx.env.get("KSPROXY_STATE_DIR").map(String::as_str).unwrap_or_default()
                )),
                "cut" => Performed {
                    truncated: true,
                    ..out("cut short".to_owned())
                },
                _ => out(format!(
                    "vault {}: {} with a token of {token} characters{note}\n",
                    text(target, "name"),
                    words.join(" ")
                )),
            })
        })
    }
    fn probe<'a>(&'a self, target: &'a Object, ctx: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        let has = ctx.secrets.contains_key(&text(target, "tokenEnv"));
        lock(&self.0.probes).push((text(target, "name"), has));
        let state = lock(&self.0.probe).clone();
        Box::pin(async move {
            match state.as_str() {
                "throw" => panic!("probe broke"),
                "" => Some("up".to_owned()),
                _ => Some(state),
            }
        })
    }
    fn agent_section(&self, target: &Object) -> String {
        format!("### vault target `{}`\n- Tool: `vault_read`", text(target, "name"))
    }
}

// --- The reviewer stand-in ---

/// The Authorization header and the body of each request of the reviewer.
type Sent = Arc<Mutex<Vec<(Option<String>, Value)>>>;

struct Model {
    base: String,
    verdict: Arc<Mutex<&'static str>>,
    seen: Sent,
}

fn model() -> Model {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let base = format!("http://{}/v1", listener.local_addr().expect("an address"));
    let (verdict, seen) = (Arc::new(Mutex::new("allow")), Arc::new(Mutex::new(Vec::new())));
    let (says, keeps) = (verdict.clone(), seen.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let (says, keeps) = (says.clone(), keeps.clone());
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream);
                let (mut length, mut authorization) = (0, None);
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or(0) == 0 {
                        return;
                    }
                    if js::trim_end(&header).is_empty() {
                        break;
                    }
                    if let Some((name, value)) = js::trim_end(&header).split_once(':') {
                        match name.to_ascii_lowercase().as_str() {
                            "content-length" => length = js::trim(value).parse().unwrap_or(0),
                            "authorization" => authorization = Some(js::trim(value).to_owned()),
                            _ => {}
                        }
                    }
                }
                let mut body = vec![0; length];
                if reader.read_exact(&mut body).is_err() {
                    return;
                }
                let body = js::parse(&String::from_utf8_lossy(&body)).unwrap_or_default();
                lock(&keeps).push((authorization, body));
                let verdict = *lock(&says);
                let content = js::stringify(&json!({"verdict": verdict, "certainty": "sure", "reason": MODEL_REASON}));
                let answer = js::stringify(&json!({"choices": [{"message": {"content": content}}]}));
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    answer.len()
                );
                reader.get_mut().write_all(format!("{head}{answer}").as_bytes()).ok();
            });
        }
    });
    Model { base, verdict, seen }
}

// --- The world ---

struct Made {
    world: World,
    control: Arc<Control>,
    kinds: Arc<Kinds>,
}

fn vault(more: Value) -> Value {
    let mut target = json!({"name": "v1", "tokenEnv": TOKEN_VAR, "description": "test vault", "allow": ALLOW});
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        target[&key] = value;
    }
    target
}

// `vaultWorld`: web1, these vault targets, the token in its variable, and further keys of the inventory.
fn made_with(vaults: Vec<Value>, more: Value) -> Made {
    let mut inventory = json!({"ssh": [web1()], "vault": vaults});
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        inventory[&key] = value;
    }
    let mut world = world(inventory);
    echo_ssh(&mut world);
    world.env.insert(TOKEN_VAR.into(), TOKEN.into());
    world.env.insert("TEST_REVIEW_KEY".into(), "k-review".into());
    let control = Arc::new(Control::default());
    let kinds = kinds_with(vec![Arc::new(Vault(control.clone()))]);
    Made { world, control, kinds }
}

fn made() -> Made {
    made_with(vec![vault(json!({}))], json!({}))
}

fn only(vaults: &[&str], web: bool) -> StartOptions {
    let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
    let mut kinds = vec![("vault".to_owned(), names(vaults))];
    if web {
        kinds.push(("ssh".to_owned(), names(&["web1"])));
    }
    StartOptions {
        named: Named {
            kinds: kinds.into_iter().collect(),
            ports: None,
        },
        ..StartOptions::default()
    }
}

impl Made {
    fn run(&self, options: StartOptions, adjust: impl FnOnce(&mut Host)) -> Running {
        let kinds = self.kinds.clone();
        session::run(&self.world.env, options, move |host| {
            host.kinds = kinds;
            host.limits.follow = Duration::from_millis(50);
            adjust(host);
        })
    }

    async fn begin(&self, options: StartOptions) -> Running {
        let run = self.run(options, |_| {});
        run.ready().await;
        run
    }

    fn socket(&self) -> String {
        paths::call_socket_path(&self.world.env).expect("the socket")
    }

    fn there(&self) -> bool {
        std::fs::metadata(self.socket()).is_ok()
    }

    async fn vault(&self, command: &str) -> (bool, String) {
        self.tool("vault_read", json!({"target": "v1", "command": command}))
            .await
    }

    async fn tool(&self, tool: &str, args: Value) -> (bool, String) {
        call(&self.world.env, &self.kinds, tool, args).await
    }

    fn calls(&self, command: Option<&str>) -> Vec<Value> {
        let mut all = entries(&self.world.env, "call");
        all.retain(|e| e["tool"] == "vault_read" && command.is_none_or(|command| e["command"] == command));
        all
    }

    fn record(&self) -> Vec<Value> {
        let session = self.world.session().expect("the session");
        session["targets"].as_array().expect("targets").clone()
    }

    fn states(&self) -> Vec<String> {
        let of = |t: &Value| {
            format!(
                "{} {} {}",
                js::to_text(&t["kind"]),
                js::to_text(&t["name"]),
                js::to_text(&t["state"])
            )
        };
        self.record().iter().map(of).collect()
    }

    async fn ask(&self, request: Value, wait: Duration, word: &str) -> ksp_base::broker::CallAnswer {
        let options = CallOptions {
            word: Some(word),
            ..CallOptions::default()
        };
        ksp_wire::broker::Link
            .call(&self.socket(), &request, wait, options)
            .await
    }

    // No file under the state folder, and no line, holds any of these.
    fn nowhere(&self, texts: &[String], needles: &[&str]) {
        let mut folders = vec![std::path::PathBuf::from(self.world.folder.at("s"))];
        let mut all = texts.to_vec();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let kind = entry.file_type().expect("a type");
                if kind.is_dir() {
                    folders.push(entry.path());
                } else if kind.is_file() {
                    all.push(String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap_or_default()).into_owned());
                }
            }
        }
        for text in &all {
            for needle in needles {
                assert!(!text.contains(needle), "{needle} found");
            }
        }
    }
}

async fn stop(run: Running) -> (String, String) {
    let (code, out, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    (out, err)
}

fn answer(text: &str) -> (bool, String) {
    (false, text.to_owned())
}

fn refused(text: &str) -> (bool, String) {
    (true, text.to_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_secret_stays_in_the_memory_of_start() {
    let mut made = made();
    // ssh writes the variables it got before it does its work.
    let log = made.world.folder.at("ssh-env.log");
    let inner = made.world.env["KSPROXY_SSH"].clone();
    let script = format!("#!/bin/sh\nenv >> '{log}'\nexec '{inner}' \"$@\"\n");
    let program = made.world.folder.script("told-ssh", &script);
    made.world.env.insert("KSPROXY_SSH".into(), program);
    let run = made.begin(only(&["v1"], true)).await;
    assert_eq!(openings_of(&made.world.env, "v1"), ["token from VAULT_TEST_TOKEN"]);
    assert!(
        has_row(&run.err.text(), "vlt UP v1 test vault 12 rules"),
        "{}",
        run.err.text()
    );
    let socket = std::fs::metadata(made.socket()).expect("the socket");
    assert!(socket.file_type().is_socket());
    assert_eq!(socket.permissions().mode() & 0o777, 0o600);
    let folder = std::fs::metadata(paths::socket_dir(&made.world.env).expect("the folder")).expect("there");
    assert_eq!(folder.permissions().mode() & 0o777, 0o700);
    assert_eq!(
        lock(&made.control.opened).last(),
        Some(&("v1".to_owned(), vec![TOKEN_VAR.to_owned()]))
    );
    assert_eq!(made.states(), ["ssh web1 up", "vault v1 up"]);

    // The agent starts ksproxy mcp with its own environment, which does not hold the user's token.
    let mut agent = made.world.env.clone();
    agent.remove(TOKEN_VAR);
    let mut replies = Vec::new();
    let mut ask = async |tool: &str, args: Value| {
        let reply = call(&agent, &made.kinds, tool, args).await;
        replies.push(reply.1.clone());
        reply
    };
    let v1 = |command: &str| json!({"target": "v1", "command": command});
    assert_eq!(
        ask("vault_read", v1("read alpha")).await,
        answer(&format!(
            "exit code: 0\n--- stdout ---\nvault v1: read alpha with a token of {} characters",
            TOKEN.len()
        ))
    );
    let (failed, keys) = ask("vault_read", v1("envkeys")).await;
    assert!(!failed && keys.contains("PATH"), "{keys}");
    assert!(!keys.lines().any(|line| line == TOKEN_VAR), "{keys}");
    for command in ["boom", "write x", "crash", "cut"] {
        ask("vault_read", v1(command)).await;
    }
    assert!(!ask("ssh_exec", json!({"server": "web1", "command": "uptime"})).await.0);
    ask("list_targets", json!({})).await;
    until("the call lines", || {
        rows(&run.out.text())
            .iter()
            .any(|row| row.contains("vlt v1") && row.contains("cut"))
    })
    .await;
    let (out, err) = stop(run).await;

    let mut texts = vec![out, err];
    texts.extend(replies);
    made.nowhere(&texts, &[TOKEN]);
    let audit = std::fs::read_to_string(made.world.state("logs/audit.log")).expect("the log");
    assert!(!audit.contains("/secret/path"), "{audit}");
    let calls = made.world.folder.read("ssh.log");
    assert!(calls.contains("-M|"), "the ssh master was started: {calls}");
    assert!(calls.contains("uptime|"), "the ssh command ran: {calls}");
    let seen = std::fs::read_to_string(&log).expect("ssh ran");
    assert!(seen.contains("KSPROXY_"));
    assert!(!seen.contains(TOKEN_VAR) && !seen.contains(TOKEN));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_allowed_call_runs_and_an_unlisted_one_is_refused_each_audited_once_and_printed_live() {
    let made = made();
    let run = made.begin(only(&["v1"], false)).await;
    assert_eq!(
        made.vault("write x").await,
        refused(&format!("REFUSED (vault v1): {}", not_listed()))
    );
    assert_eq!(
        made.vault("fail key9").await,
        refused("exit code: 3\n--- stderr ---\nno such key key9")
    );
    made.vault("read alpha").await;
    let row = |out: &str, parts: &[&str]| rows(out).iter().any(|row| parts.iter().all(|part| row.contains(part)));
    until("the call lines", || row(&run.out.text(), &["vlt v1 ok", "read alpha"])).await;
    let out = run.out.text();
    assert!(row(&out, &["vlt v1 DENIED write x [not on allowlist]"]), "{out}");
    assert!(row(&out, &["vlt v1 exit 3", "fail key9"]), "{out}");

    let denied = made.calls(Some("write x"));
    assert_eq!(denied.len(), 1);
    let denied = &denied[0];
    let mut keys: Vec<&str> = denied
        .as_object()
        .expect("an entry")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "callId",
            "command",
            "decision",
            "event",
            "kind",
            "reason",
            "ruleAt",
            "rulesVersion",
            "short",
            "target",
            "tool",
            "ts"
        ]
    );
    let rules = ksp_base::rules_id::rules_id("vault", Some(&json!(ALLOW)), None).expect("an id");
    let of = |e: &Value, key: &str| js::to_text(&e[key]);
    assert_eq!(of(denied, "ruleAt"), "none");
    assert_eq!(of(denied, "rulesVersion"), rules);
    assert_eq!(
        (of(denied, "kind"), of(denied, "short")),
        ("vlt".into(), "not on allowlist".into())
    );
    let allowed = made.calls(Some("read alpha"));
    assert_eq!(allowed.len(), 1);
    let allowed = &allowed[0];
    assert!(allowed.get("rule").is_none());
    assert_eq!(of(allowed, "decision"), "allowed");
    assert_eq!(of(allowed, "ruleAt"), "allow[0]");
    assert_eq!(of(allowed, "rulesVersion"), rules);
    let found = ksp_web::rules_history::rule_text_at(&made.kinds, &made.world.env, "vault", "v1", &rules, "allow[0]");
    assert_eq!(found.as_deref(), Some("read *"));
    assert_eq!((&allowed["exitCode"], &allowed["timedOut"]), (&json!(0), &json!(false)));
    assert_eq!(allowed["spawnError"], Value::Null);
    assert!(allowed["durationMs"].as_u64().is_some());
    let printed = format!("vault v1: read alpha with a token of {} characters\n", TOKEN.len());
    assert_eq!(allowed["stdoutBytes"], json!(printed.len()));
    assert_eq!(allowed["stderrBytes"], json!(0));
    let (out, err) = stop(run).await;
    assert!(row(&err, &["CLOSED 3 calls: 1 ok, 1 failed, 1 denied"]), "{err}");
    // Each call that ran has a call_start with the callId of its end, and start neither prints nor counts it.
    assert!(!out.contains("STARTED") && !err.contains("STARTED"));
    let started = entries(&made.world.env, "call_start");
    let commands: Vec<String> = started.iter().map(|e| of(e, "command")).collect();
    assert_eq!(commands, ["fail key9", "read alpha"]);
    for start in &started {
        assert_eq!(made.calls(Some(&of(start, "command")))[0]["callId"], start["callId"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_audit_entry_that_start_cannot_write_is_said_and_the_answer_is_unchanged() {
    // As root a file cannot be made unwritable.
    // SAFETY: geteuid only reads.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let made = made();
    let run = made.begin(only(&["v1"], false)).await;
    let log = made.world.state("logs/audit.log");
    std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o400)).expect("set");
    let (failed, text) = made.vault("read a").await;
    until("the line", || {
        run.err.text().contains("ksproxy: could not write audit log: ")
    })
    .await;
    std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o600)).expect("set");
    assert!(!failed, "{text}");
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_mcp_side_checks_the_arguments_and_the_target_and_audits_each_refusal_once() {
    let made = made();
    let run = made.begin(only(&["v1"], false)).await;
    let before = made.world.log().len();
    let args = |target: Value, command: Value| json!({"target": target, "command": command});
    assert_eq!(
        made.tool("vault_read", args("v1".into(), 5.into())).await,
        refused("invalid arguments: command must be a string")
    );
    assert_eq!(
        made.tool("vault_read", args(7.into(), "read a".into())).await,
        refused("invalid arguments: target must be a string")
    );
    let timed = json!({"target": "v1", "command": "read a", "timeout_seconds": 0});
    assert_eq!(
        made.tool("vault_read", timed).await.1,
        "invalid arguments: timeout_seconds must be an integer from 1 to 600"
    );
    assert_eq!(
        made.tool("vault_read", args("nope".into(), "read a".into())).await,
        refused("unknown vault target \"nope\". Open targets: v1")
    );
    assert_eq!(made.world.log().len(), before + 4);
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn perform_failures_are_refusals_with_the_fixed_text_and_the_limits_of_time_and_output_hold() {
    let made = made();
    let run = made.begin(only(&["v1"], false)).await;
    let failed = "REFUSED (vault v1): the call failed inside the session";
    for command in ["boom", "crash"] {
        assert_eq!(made.vault(command).await, refused(failed), "{command}");
        let entry = &made.calls(Some(command))[0];
        assert_eq!(entry["decision"], "refused", "{command}");
        assert_eq!(entry["short"], "call failed", "{command}");
        assert_eq!(entry["reason"], "the call failed inside the session", "{command}");
    }

    let from = Instant::now();
    let timed = |command: &str| json!({"target": "v1", "command": command, "timeout_seconds": 1});
    // A call that timed out loses the last 1 KiB of each stream back to a newline: the short partial line goes.
    assert_eq!(
        made.tool("vault_read", timed("hang")).await,
        refused("timed out after 1s\n[stdout cut: the stream did not end on its own, so its end was left out]")
    );
    assert_eq!(
        made.tool("vault_read", timed("stuck")).await,
        refused("timed out after 1s")
    );
    assert!(from.elapsed() < Duration::from_secs(10), "{:?}", from.elapsed());
    let stuck = &made.calls(Some("stuck"))[0];
    assert_eq!((&stuck["timedOut"], &stuck["exitCode"]), (&json!(true), &Value::Null));

    let (failed, flood) = made.vault("flood").await;
    let head = "exit code: 0\n[stdout cut at 256 KiB: the rest was left out]\n--- stdout ---\n";
    assert!(!failed);
    assert!(
        flood == format!("{head}{}", "f".repeat(262_144)),
        "{} {:.200}",
        flood.len(),
        flood
    );
    assert!(made.calls(Some("flood"))[0]["stdoutBytes"].as_u64() > Some(262_244));
    // A stream that its reader stopped did not end on its own: it loses its last 1 KiB back to a newline.
    assert_eq!(
        made.vault("cut").await.1,
        "exit code: 0\n[stdout cut: the stream did not end on its own, so its end was left out]"
    );
    let (failed, ctl) = made.vault("ctl").await;
    let head = "exit code: 0\n[stdout cut at 256 KiB: the rest was left out; showing 128 KiB]\n--- stdout ---\n";
    assert!(!failed);
    assert!(
        ctl == format!("{head}{}", "\u{1}".repeat(131_072)),
        "{} {:.200}",
        ctl.len(),
        ctl
    );
    assert_eq!(made.calls(Some("ctl"))[0]["decision"], "allowed");
    assert_eq!(
        made.vault("where").await.1,
        "exit code: 0\n--- stdout ---\nstate in <ksproxy>/x"
    );
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reviewed_brokered_call_goes_through_the_review_service_with_the_same_checks_on_the_words() {
    let model = model();
    let reviewers = json!({"reviewers": {"r1": {"baseUrl": model.base, "model": "m", "keyEnv": "TEST_REVIEW_KEY"}}});
    let review = json!({"review": {"reviewer": "r1", "policy": POLICY}});
    let made = made_with(vec![vault(review)], reviewers);
    let run = made.begin(only(&["v1"], false)).await;
    assert!(
        has_row(&run.err.text(), "vlt REVIEW v1 reviewer r1, accepts sure"),
        "{}",
        run.err.text()
    );
    assert_eq!(made.record()[0]["review"], json!(true));
    let folder = paths::socket_dir(&made.world.env).expect("the folder");
    assert!(std::fs::metadata(format!("{folder}/review-sock")).is_ok());

    let (failed, approved) = made.vault("list keys").await;
    assert!(!failed);
    assert_eq!(
        approved,
        format!(
            "exit code: 0\n--- stdout ---\nvault v1: list keys with a token of {} characters",
            TOKEN.len()
        )
    );
    {
        let seen = lock(&model.seen);
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].0.as_deref(), Some("Bearer k-review"));
        let subject = seen[0].1["messages"][1]["content"].as_str().expect("a text");
        assert_eq!(
            js::parse(subject).expect("JSON"),
            json!({"policy": POLICY, "target": {"kind": "vault", "name": "v1"}, "command": ["list", "keys"]})
        );
    }
    assert!(!made.vault("list keys").await.0);
    assert_eq!(lock(&model.seen).len(), 1, "the second ask is answered from the cache");
    let entry = &made.calls(Some("list keys"))[0];
    assert_eq!(entry["ruleAt"], "review");
    assert_eq!(entry["review"], json!({"certainty": "sure", "reason": MODEL_REASON}));

    *lock(&model.verdict) = "refuse";
    let dropped = made.vault("drop keys").await;
    assert_eq!(
        dropped,
        refused(&format!(
            "REFUSED (vault v1): {}. The reviewer did not approve it.",
            not_listed()
        ))
    );
    assert_eq!(
        made.calls(Some("drop keys"))[0]["short"],
        format!("model refused: {MODEL_REASON}").as_str()
    );

    let many: Vec<String> = (0..65).map(|i| format!("w{i}")).collect();
    let not_sent = made.vault(&many.join(" ")).await;
    assert_eq!(
        not_sent.1,
        format!(
            "REFUSED (vault v1): {}. It was not sent to the reviewer: the command has more than 64 words.",
            not_listed()
        )
    );
    assert_eq!(lock(&model.seen).len(), 2);
    let line = format!("list keys (model: {MODEL_REASON})");
    until("the reviewed line", || {
        rows(&run.out.text()).iter().any(|row| row.contains(&line))
    })
    .await;
    stop(run).await;
    for text in [approved, dropped.1, not_sent.1] {
        assert!(!text.contains(MODEL_REASON));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_or_empty_variable_or_a_token_file_that_cannot_be_used_skips_the_target() {
    let mut missing = made();
    missing.world.env.remove(TOKEN_VAR);
    let run = missing.begin(only(&["v1"], true)).await;
    assert_eq!(openings_of(&missing.world.env, "v1"), ["token from VAULT_TEST_TOKEN"]);
    let row = "vlt SKIPPED v1 test vault VAULT_TEST_TOKEN is not set";
    assert!(has_row(&run.err.text(), row), "{}", run.err.text());
    assert_eq!(missing.states(), ["ssh web1 up"]);
    // The call service starts when a brokered target is selected, also when none of them opened.
    assert!(missing.there());
    stop(run).await;

    let mut empty = made();
    empty.world.env.insert(TOKEN_VAR.into(), String::new());
    let (code, _, err) = empty.run(only(&["v1"], false), |_| {}).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    assert!(has_row(&err, row), "{err}");
    assert!(err.contains("nothing could be opened"), "{err}");

    let files = fake::Folder::new();
    let (good, blank, absent) = (
        files.at("token-good"),
        files.at("token-blank"),
        files.at("token-absent"),
    );
    std::fs::write(&good, format!("{FILE_TOKEN}\n")).expect("written");
    std::fs::write(&blank, "\n").expect("written");
    let with =
        |name: &str, file: &str| json!({"name": name, "tokenEnv": TOKEN_VAR, "tokenFile": file, "allow": ["read *"]});
    let made = made_with(
        vec![with("v1", &good), with("v2", &blank), with("v3", &absent)],
        json!({}),
    );
    let run = made.begin(only(&["v1", "v2", "v3"], false)).await;
    let err = run.err.text();
    assert!(has_row(&err, &format!("vlt SKIPPED v2 {blank} is empty")), "{err}");
    assert!(
        has_row(&err, &format!("vlt SKIPPED v3 {absent} cannot be read")),
        "{err}"
    );
    let want = format!(
        "exit code: 0\n--- stdout ---\nvault v1: read a with a token of {} characters and a file of {} characters",
        TOKEN.len(),
        FILE_TOKEN.len()
    );
    assert_eq!(made.vault("read a").await.1, want);
    // The kind gets the secrets as a map, whose names are in their own order.
    assert_eq!(
        lock(&made.control.opened).last(),
        Some(&("v1".to_owned(), vec![good.clone(), TOKEN_VAR.to_owned()]))
    );
    let (out, err) = stop(run).await;
    made.nowhere(&[out, err], &[FILE_TOKEN]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_secret_shorter_than_8_characters_gets_no_warning_and_neither_it_nor_its_length_shows() {
    let (short, short_file) = ("Q%x", "W%k~");
    let files = fake::Folder::new();
    let held = files.at("token-short");
    std::fs::write(&held, format!("{short_file}\n")).expect("written");
    let of = |name: &str, env: &str| vault(json!({"name": name, "tokenEnv": env}));
    let mut second = of("v2", "VAULT_EIGHT_TOKEN");
    second["tokenFile"] = held.into();
    let mut third = of("v3", "VAULT_SHORT_TOKEN");
    third["tokenFile"] = files.at("token-absent").into();
    let mut made = made_with(vec![of("v1", "VAULT_SHORT_TOKEN"), second, third], json!({}));
    made.world.env.insert("VAULT_SHORT_TOKEN".into(), short.into());
    made.world.env.insert("VAULT_EIGHT_TOKEN".into(), "exactly8".into());
    // A form of each token: its first three characters, so the form of the 8-character token is short.
    made.control.forms.store(true, Ordering::SeqCst);
    let run = made.begin(only(&["v1", "v2", "v3"], false)).await;
    let err = run.err.text();
    assert!(has_row(&err, "vlt UP v1 test vault 12 rules"), "{err}");
    assert!(!err.contains("shorter than 8"), "{err}");
    assert!(
        !entries(&made.world.env, "target_warn")
            .iter()
            .any(|e| e["kind"] == "vlt")
    );
    let (out, _) = stop(run).await;
    let audit = std::fs::read_to_string(made.world.state("logs/audit.log")).expect("the log");
    for text in [err, out, audit] {
        for needle in [short_file, short, "3 characters", "4 characters"] {
            assert!(!text.contains(needle), "{needle}: {text}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn start_trusts_only_its_own_memory_a_target_added_or_widened_in_session_json_gains_nothing() {
    let made = made();
    let run = made.begin(only(&["v1"], false)).await;
    let mut session = made.world.session().expect("the session");
    session["targets"][0]["allow"] = json!(["..."]);
    let ghost = json!({"kind": "vault", "name": "ghost", "description": "", "allow": ["..."],
        "tokenEnv": TOKEN_VAR, "state": "up"});
    session["targets"].as_array_mut().expect("targets").push(ghost);
    std::fs::write(made.world.state("session/session.json"), js::stringify(&session)).expect("written");
    let args = json!({"target": "ghost", "command": "read a"});
    assert_eq!(
        made.tool("vault_read", args).await,
        refused("REFUSED (vault ghost): this target is not open in the session")
    );
    assert_eq!(
        made.vault("write x").await,
        refused(&format!("REFUSED (vault v1): {}", not_listed()))
    );
    let ghost: Vec<Value> = entries(&made.world.env, "call")
        .into_iter()
        .filter(|e| e["target"] == "ghost")
        .collect();
    assert_eq!(ghost[0]["decision"], "refused");
    assert_eq!(ghost[0]["short"], "target not open");
    assert_eq!(ghost[0]["kind"], "vlt");
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_process_that_talks_to_the_call_socket_gets_only_what_a_rule_allows() {
    let made = made();
    let run = made.begin(only(&["v1"], true)).await;
    let ask = async |kind: &str, name: &str, input: Value, seconds: u64| {
        let request = json!({"kind": kind, "name": name, "input": input, "timeoutSeconds": seconds});
        let got = made.ask(request, Duration::from_secs(10), "x").await;
        (got.answer.is_error, got.answer.text)
    };
    assert_eq!(
        ask("vault", "v1", json!(["read", "a"]), 5).await,
        refused("invalid arguments: command must be a string")
    );
    assert_eq!(
        ask("vault", "v1", "write x".into(), 5).await,
        refused(&format!("REFUSED (vault v1): {}", not_listed()))
    );
    let not_open = "REFUSED: this target is not open in the session";
    assert_eq!(ask("ssh", "web1", "uptime".into(), 5).await, refused(not_open));
    assert_eq!(ask("nothing", "web1", "uptime".into(), 5).await, refused(not_open));
    assert_eq!(
        ask("vault", "v1", "read a".into(), 0).await,
        refused("REFUSED: the call could not be read")
    );
    assert!(!ask("vault", "v1", "read a".into(), 5).await.0);
    let shapes: Vec<String> = made
        .calls(None)
        .iter()
        .map(|e| {
            let why = e.get("short").or_else(|| e.get("ruleAt")).map(js::to_text);
            format!(
                "{} {} {}",
                js::stringify(&e["command"]),
                js::to_text(&e["decision"]),
                why.unwrap_or_default()
            )
        })
        .collect();
    assert_eq!(
        shapes,
        [
            "null refused invalid arguments",
            "\"write x\" refused not on allowlist",
            "\"read a\" allowed allow[0]",
        ]
    );
    stop(run).await;
}

// What asking the call socket gives once the session is over.
async fn not_answered(made: &Made) {
    let request = json!({"kind": "vault", "name": "v1", "input": "read a", "timeoutSeconds": 5});
    let got = made.ask(request, Duration::from_secs(2), "vault").await;
    assert_eq!(got.answer.text, "REFUSED (vault v1): the session did not answer");
    let not_sent = got.not_sent.expect("not sent");
    assert_eq!(
        (not_sent.reason.as_ref(), not_sent.short.as_ref()),
        ("the session did not answer", "session did not answer")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn every_way_of_stopping_closes_the_call_service_and_removes_the_socket() {
    for signal in [Signal::Interrupt, Signal::Terminate, Signal::HangUp] {
        let made = made();
        let run = made.begin(only(&["v1"], false)).await;
        assert!(made.there(), "{signal:?}");
        run.signals.send(signal);
        let (code, _, err) = run.ended().await;
        assert_eq!(code, Ok(0), "{signal:?}: {err}");
        assert!(!made.there(), "{signal:?}");
        not_answered(&made).await;
    }
    // The output that is closed: the next line of a call cannot be written.
    let made = made();
    let kinds = made.kinds.clone();
    let term = term::launch(&made.world.env, only(&["v1"], false), term::plain(), move |host, _| {
        host.kinds = kinds;
        host.limits.follow = Duration::from_millis(50);
    });
    term.shows("Ctrl-C closes every connection.").await;
    assert!(made.there());
    term.out.closed.store(true, Ordering::SeqCst);
    made.vault("read a").await;
    term.ended().await.0.expect("an exit code");
    assert!(!made.there());
    not_answered(&made).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_in_flight_ends_as_a_refusal_when_the_session_stops_and_does_not_hold_the_stop_back() {
    let made = Arc::new(made());
    let run = made.begin(only(&["v1"], false)).await;
    let in_flight = |command: &str| {
        let (made, command) = (made.clone(), command.to_owned());
        tokio::spawn(async move {
            let args = json!({"target": "v1", "command": command, "timeout_seconds": 120});
            made.tool("vault_read", args).await
        })
    };
    let (hanging, stuck) = (in_flight("hang"), in_flight("stuck"));
    until("both calls to start", || {
        entries(&made.world.env, "call_start").len() == 2
    })
    .await;
    let from = Instant::now();
    stop(run).await;
    assert!(from.elapsed() < Duration::from_secs(5), "{:?}", from.elapsed());
    for reply in [hanging, stuck] {
        assert_eq!(
            reply.await.expect("the call"),
            refused("REFUSED (vault v1): the session did not answer")
        );
    }
    until("perform to see the abort", || {
        made.control.aborted.load(Ordering::SeqCst) == 1
    })
    .await;
    assert!(!made.there());
}

async fn listed(made: &Made) -> String {
    let (_, text) = made.tool("list_targets", json!({})).await;
    js::to_text(&js::parse(&text).expect("JSON")["targets"][0]["state"])
}

#[tokio::test(flavor = "multi_thread")]
async fn list_targets_shows_a_brokered_target_down_when_the_call_socket_is_gone() {
    let made = made();
    let run = made.begin(only(&["v1"], false)).await;
    assert_eq!(listed(&made).await, "up");
    std::fs::remove_file(made.socket()).expect("removed");
    assert_eq!(listed(&made).await, "down");
    assert_eq!(
        made.vault("read a").await,
        refused("REFUSED (vault v1): the session did not answer")
    );
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_health_round_asks_the_probe_with_the_secret_and_says_down_and_up() {
    let made = made();
    let mut options = only(&["v1"], false);
    options.verbose = true;
    let run = made.begin(options).await;
    let probes = || lock(&made.control.probes).len();
    let before = probes();
    *lock(&made.control.probe) = "throw".into();
    until("two probes", || probes() >= before + 2).await;
    *lock(&made.control.probe) = "down".into();
    until("the DOWN line", || {
        rows(&run.err.text())
            .iter()
            .any(|row| row == "vlt v1 DOWN vault is not answering")
    })
    .await;
    *lock(&made.control.probe) = "up".into();
    until("the UP line", || {
        rows(&run.err.text()).iter().any(|row| row == "vlt v1 UP vault is back")
    })
    .await;
    assert!(
        lock(&made.control.probes)
            .iter()
            .all(|(name, has)| name == "v1" && *has)
    );
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_service_that_cannot_start_leaves_the_brokered_targets_down_with_a_warning() {
    let made = made();
    let run = made.run(only(&["v1"], false), |host| {
        host.hooks.fail_calls = Some("no socket for you".into())
    });
    run.ready().await;
    let err = run.err.text();
    assert!(
        has_row(&err, "vlt WARN v1 calls are off: could not start the call service"),
        "{err}"
    );
    until("READY", || {
        rows(&run.out.text()).iter().any(|row| row.contains("READY 1 targets"))
    })
    .await;
    assert_eq!(listed(&made).await, "down");
    assert_eq!(
        made.vault("read a").await,
        refused("REFUSED (vault v1): the session did not answer")
    );
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_socket_path_that_is_too_long_stops_the_start_before_anything_opens() {
    let mut made = made();
    let long = made.world.folder.at(&"d".repeat(90));
    made.world.env.insert("KSPROXY_STATE_DIR".into(), long);
    let (code, _, err) = made.run(only(&["v1"], false), |_| {}).ended().await;
    assert_eq!(code, Ok(1), "{err}");
    let said = err.lines().any(|line| {
        line.starts_with("socket path too long (")
            && line.contains("limit 100): ")
            && line.contains("call-sock; set KSPROXY_STATE_DIR")
    });
    assert!(said, "{err}");
    assert!(!err.contains("OPENING"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_usable_call_socket_path_the_mcp_side_refuses_and_reports_the_target_down() {
    let made = made();
    let mut env = made.world.env.clone();
    let long = made.world.folder.at(&"d".repeat(90));
    env.insert("KSPROXY_STATE_DIR".into(), long.clone());
    let target = json!({"kind": "vault", "name": "v1", "description": "", "allow": ["read *"], "state": "up"});
    let down = Some(Value::from("down"));
    assert_eq!(ksp_agent::tools::target_state(&made.kinds, &target, &env).await, down);
    let session = format!("{long}/session");
    std::fs::create_dir_all(&session).expect("the folder");
    let record = json!({"version": 1, "pid": std::process::id(), "startedAt": "now", "targets": [target]});
    std::fs::write(format!("{session}/session.json"), js::stringify(&record)).expect("written");
    let args = json!({"target": "v1", "command": "read a"});
    assert_eq!(
        call(&env, &made.kinds, "vault_read", args).await,
        refused("REFUSED (vault v1): the session did not answer")
    );
    assert_eq!(
        ksp_agent::tools::target_state(&made.kinds, &target, &made.world.env).await,
        down
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stale_call_socket_is_sent_no_exit() {
    let made = made();
    let folder = paths::socket_dir(&made.world.env).expect("the folder");
    paths::ensure_dir(&folder).expect("the folder");
    std::fs::write(made.socket(), "left over").expect("written");
    let run = made.begin(only(&["v1"], true)).await;
    assert!(
        std::fs::metadata(made.socket())
            .expect("the socket")
            .file_type()
            .is_socket()
    );
    let calls = made.world.folder.read("ssh.log");
    assert!(!calls.contains(&made.socket()), "{calls}");
    assert!(!made.vault("read a").await.0);
    stop(run).await;
}
