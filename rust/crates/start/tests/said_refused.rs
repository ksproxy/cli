//! test/refused-start.test.js and test/refused-many.test.js: a credential refused while start runs. start writes one
//! DOWN line with the reason, the health round passes over the target, session.json gets state down and the reason, and
//! every later call is refused at once. The servers are the HTTP stand-in on 127.0.0.1; the cases that the mcp kind
//! cannot steer use a test kind, rfs.
//!
//! Not here: the part of the case of a refusal while the session is written that comes as the follower of the log starts
//! (no test can act at that moment from outside); the part that comes before session.json is written is.

#[path = "support/fake.rs"]
mod fake;
#[path = "../../mcpkind/tests/common/http.rs"]
mod http;
#[path = "../../mcpkind/tests/common/mcp.rs"]
mod mcp;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;
#[path = "reconnect_support/tty.rs"]
mod tty;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ksp_base::allowlist::{Allow, decide, tokenize_ssh_command};
use ksp_base::checks::Checked;
use ksp_base::mcp_names::{LOGIN_ENDED, REFUSED_REASONS};
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Decided, Detail, Hook, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, Performed,
    RecordCtx, SessionFile, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, js, paths};
use ksp_mcpkind::kind::McpKind;
use ksp_start::signals::Signal;
use ksp_start::start::{Host, StartOptions};
use serde_json::{Value, json};
use tokio::sync::watch;

use said_support::*;
use session::{Running, World};
use term::{Term, launch_many, plain, project};
use tty::Tty;

const GOOD: &str = "good-value";
const CF: &str = "CF_API_TOKEN";
const JIRA: &str = "JIRA_TOKEN";
const TYPED: &str = "TYPED_TOKEN";
const STORED: &str = "STORED_TOKEN";
const USER: &str = "CF_USER";
const TOKEN_REFUSED: &str = "the server refused the token";
const BUS: &str = "unix:path=/run/user/1000/bus";

pub fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn not_available(name: &str) -> String {
    format!("the target {name} is not available: its login must be renewed by the owner")
}

/// What the test keeps of the test kind.
#[derive(Default)]
struct Steer {
    told: Mutex<HashMap<String, Hook>>,
    probes: Mutex<Vec<String>>,
    refuse_at_probe: Mutex<Option<String>>,
    /// How many times `early` opened.
    early: AtomicUsize,
}

/// The kinds rfs, rfm and gte of the JavaScript files.
struct Rfs {
    names: &'static Names,
    tool: &'static Tool,
    steer: Arc<Steer>,
    /// `early` is refused only at its first open.
    once: bool,
    gate: Option<watch::Sender<bool>>,
}

macro_rules! rfs {
    ($key:literal, $steer:expr) => {
        Rfs {
            names: &Names {
                key: $key,
                flag: None,
                label: $key,
                word: $key,
                noun: concat!($key, " target"),
                count_noun: concat!($key, " target(s)"),
            },
            tool: &Tool {
                name: concat!($key, "_call"),
                name_key: "target",
                detail_key: "command",
                detail: Detail::Text,
            },
            steer: $steer,
            once: false,
            gate: None,
        }
    };
}

type Live = Mutex<Option<&'static str>>;

fn text(object: &Object, key: &str) -> String {
    object.get(key).map(js::to_text).unwrap_or_default()
}

impl Kind for Rfs {
    fn names(&self) -> &'static Names {
        self.names
    }
    fn tool(&self) -> &'static Tool {
        self.tool
    }
    fn definition(&self) -> Value {
        json!({"name": self.tool.name, "description": "A test object.", "inputSchema": {"type": "object"}})
    }
    fn tool_bullet(&self) -> &'static str {
        "- reach a test object."
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, _: &str, _: &mut ValidateCtx<'_>) -> Checked<Object> {
        let mut target = entry.clone();
        target.insert("kind".into(), self.names.key.into());
        target.entry("description").or_insert_with(|| "".into());
        Ok(target)
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        "a test object".to_owned()
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            if let Some(gate) = &self.gate {
                let mut gate = gate.subscribe();
                gate.wait_for(|open| *open).await.ok();
            }
            let name = text(target, "name");
            let live: Arc<Live> = Arc::default();
            let (kept, core) = (live.clone(), ctx.on_refused.clone());
            let tell: Hook = Arc::new(move |reason: &str| {
                if let Some(known) = REFUSED_REASONS.iter().find(|known| **known == reason) {
                    lock(&kept).get_or_insert(known);
                }
                if let Some(core) = &core {
                    core(reason);
                }
            });
            lock(&self.steer.told).insert(name.clone(), tell.clone());
            if name == "early" && (self.steer.early.fetch_add(1, Ordering::SeqCst) == 0 || !self.once) {
                tell(TOKEN_REFUSED);
            }
            if name == "odd" {
                tell("the server is tired");
            }
            if name.starts_with("gone") {
                return Err(OpenFailed::from("it went away".to_owned()));
            }
            Ok(Opened {
                target: target.clone(),
                held: Some(live),
                ..Opened::default()
            })
        })
    }
    fn refused_reason(&self, opened: &Opened) -> Option<&'static str> {
        let live = opened.held.as_deref()?.downcast_ref::<Live>()?;
        *lock(live)
    }
    fn record(&self, opened: &Opened, _: &RecordCtx<'_>) -> Object {
        let mut record = Object::new();
        record.insert("kind".into(), self.names.key.into());
        for key in ["name", "description", "allow"] {
            record.insert(key.into(), opened.target.get(key).cloned().unwrap_or(Value::Null));
        }
        record.insert("state".into(), "up".into());
        record
    }
    fn session_files(&self, opened: &[&Opened], _: &Env) -> Vec<SessionFile> {
        if opened.iter().any(|one| text(&one.target, "name") == "atfiles") {
            let told = lock(&self.steer.told).get("atfiles").cloned();
            if let Some(tell) = told {
                tell(TOKEN_REFUSED);
            }
        }
        Vec::new()
    }
    fn down_message(&self, _: &Object, state: &str, _: &Opened) -> String {
        format!("the test object is {state}")
    }
    fn back_message(&self) -> &'static str {
        "the test object is back"
    }
    fn brokered(&self) -> bool {
        true
    }
    fn decide(&self, target: &Object, input: &Value, _: &Env) -> Decided {
        let words = match tokenize_ssh_command(&js::to_text(input)) {
            Ok(words) => words,
            Err(error) => return error.into(),
        };
        let allow = target.get("allow").map(Allow::read).and_then(Result::ok);
        let ruled = decide(&words, &allow.unwrap_or_else(|| Allow::Rules(Vec::new())));
        Decided {
            argv: Some(words),
            ..ruled.into()
        }
    }
    fn perform<'a>(&'a self, _: &'a Object, _: &'a Decided, _: CallCtx<'a>) -> Boxed<'a, Result<Performed, String>> {
        Box::pin(async {
            Ok(Performed {
                exit_code: Some(0),
                stdout: "pong\n".to_owned(),
                ..Performed::default()
            })
        })
    }
    fn probe<'a>(&'a self, target: &'a Object, _: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        let name = text(target, "name");
        lock(&self.steer.probes).push(name.clone());
        if lock(&self.steer.refuse_at_probe).as_deref() == Some(name.as_str()) {
            let told = lock(&self.steer.told).get(&name).cloned();
            if let Some(tell) = told {
                tell(TOKEN_REFUSED);
            }
        }
        Box::pin(async { Some("up".to_owned()) })
    }
    fn agent_section(&self, target: &Object) -> String {
        format!("### {} target `{}`", self.names.key, text(target, "name"))
    }
}

// The mcp kind with a health ping at every round.
fn kinds(more: Vec<Arc<dyn Kind>>) -> Arc<Kinds> {
    let mut kinds = ksp_kinds::all();
    kinds.0.retain(|kind| kind.names().key != "mcp");
    let mut remote = McpKind::default();
    remote.limits.ping_every = Duration::ZERO;
    kinds.0.push(Arc::new(remote));
    kinds.0.extend(more);
    Arc::new(kinds)
}

// --- The stand-in servers ---

struct Served {
    server: mcp::McpHttp,
    refusing: Arc<std::sync::atomic::AtomicBool>,
}

fn tools() -> Value {
    json!([{"name": "tool_1", "inputSchema": {"type": "object",
        "properties": {"key": {"type": "string"}, "standIn": {"type": "object"}}}}])
}

/// A stand-in that takes the bearer token good-value until refusing is set.
async fn serve() -> Served {
    let server = mcp::McpHttp::new(json!({"tools": tools(), "oauth": {"authServer": "http://127.0.0.1:9"}})).await;
    let refusing = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let refuses = refusing.clone();
    lock(&server.tokens).accept = Some(Box::new(move |token: &str| {
        token == GOOD && !refuses.load(Ordering::SeqCst)
    }));
    Served { server, refusing }
}

impl Served {
    fn refuse(&self) {
        self.refusing.store(true, Ordering::SeqCst);
    }
}

fn remote(name: &str, server: &mcp::McpHttp, more: Value) -> Value {
    let mut target = json!({"name": name, "url": server.url, "login": "token", "tokenEnv": CF, "allow": ["tool_1"]});
    for (key, value) in more.as_object().cloned().unwrap_or_default() {
        target[&key] = value;
    }
    target
}

fn made(inventory: &Value, vars: &[(&str, &str)]) -> World {
    let mut world = world(inventory.clone());
    for (name, value) in vars {
        world.env.insert((*name).into(), (*value).into());
    }
    world
}

fn all() -> StartOptions {
    StartOptions {
        all: true,
        ..StartOptions::default()
    }
}

async fn begin_with(world: &World, kinds: &Arc<Kinds>, adjust: impl FnOnce(&mut Host)) -> Running {
    let kinds = kinds.clone();
    let run = session::run(&world.env, all(), move |host: &mut Host| {
        host.kinds = kinds;
        host.limits.follow = Duration::from_millis(50);
        adjust(host);
    });
    run.ready().await;
    run
}

async fn begin(world: &World, kinds: &Arc<Kinds>) -> Running {
    begin_with(world, kinds, |_| {}).await
}

async fn stop(run: Running) -> (String, String) {
    let (code, out, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    (out, err)
}

async fn mcp_call(world: &World, kinds: &Kinds, target: &str, args: Value) -> (bool, String) {
    let args = json!({"target": target, "tool": "tool_1", "arguments": args});
    call(&world.env, kinds, "mcp_call", args).await
}

fn ok(args: Value) -> (bool, String) {
    (
        false,
        format!(
            "exit code: 0\n--- stdout ---\ncalled tool_1 with {}",
            js::stringify(&args)
        ),
    )
}

fn met_refusal(name: &str) -> (bool, String) {
    (true, format!("exit code: 1\n--- stderr ---\n{}", not_available(name)))
}

fn refused_at_once(name: &str, word: &str) -> (bool, String) {
    (true, format!("REFUSED ({word} {name}): {}", not_available(name)))
}

fn of_target(env: &Env, event: &str, name: &str) -> Vec<Value> {
    let mut all = entries(env, event);
    all.retain(|entry| entry["target"] == name);
    all
}

fn downs(env: &Env, name: &str) -> Vec<String> {
    of_target(env, "target_down", name)
        .iter()
        .map(|entry| js::to_text(&entry["message"]))
        .collect()
}

fn backs(env: &Env, name: &str) -> usize {
    of_target(env, "target_recovered", name).len()
}

fn count(text: &str, check: impl Fn(&str) -> bool) -> usize {
    rows(text).iter().filter(|row| check(row)).count()
}

fn refused_row(row: &str) -> bool {
    row == format!("mcp cloudflare DOWN {TOKEN_REFUSED}")
}

fn pings(served: &Served) -> usize {
    served.server.sent("server/discover").len()
}

// Waits for `more` further health rounds of the target of this server.
async fn rounds(served: &Served, more: usize) {
    let want = pings(served) + more;
    until("more health rounds", || pings(served) >= want).await;
}

fn record(env: &Env, at: usize) -> Value {
    let dir = paths::session_dir(env).expect("the folder");
    let text = std::fs::read_to_string(format!("{dir}/session.json")).expect("the session");
    js::parse(&text).expect("JSON")["targets"][at].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_down_line_with_a_fixed_reason_and_no_up() {
    let (cloudflare, jira) = (serve().await, serve().await);
    let inventory = json!({"mcp": [remote("cloudflare", &cloudflare.server, json!({})),
        remote("jira", &jira.server, json!({"tokenEnv": JIRA}))]});
    let world = made(&inventory, &[(CF, GOOD), (JIRA, GOOD)]);
    let kinds = kinds(vec![]);
    let run = begin(&world, &kinds).await;
    assert_eq!(mcp_call(&world, &kinds, "cloudflare", json!({})).await, ok(json!({})));
    cloudflare.refuse();
    assert_eq!(
        mcp_call(&world, &kinds, "cloudflare", json!({})).await,
        met_refusal("cloudflare")
    );
    // The line is there when the answer comes, not at the next health round.
    assert_eq!(count(&run.err.text(), refused_row), 1, "{}", run.err.text());
    assert_eq!(downs(&world.env, "cloudflare"), [TOKEN_REFUSED]);
    assert_eq!(of_target(&world.env, "target_down", "cloudflare")[0]["kind"], "mcp");
    rounds(&jira, 3).await;
    for _ in 0..2 {
        assert_eq!(
            mcp_call(&world, &kinds, "cloudflare", json!({})).await,
            refused_at_once("cloudflare", "mcp")
        );
    }
    let err = run.err.text();
    assert_eq!(count(&err, refused_row), 1, "{err}");
    assert_eq!(
        count(&err, |row| row.starts_with("mcp UP ")),
        2,
        "the two UP rows of the open: {err}"
    );
    assert_eq!(count(&err, |row| row.contains("DOWN")), 1, "{err}");
    let later_up = err
        .lines()
        .filter(|line| line.as_bytes().get(2) == Some(&b':') && line.contains(" UP "));
    assert_eq!(later_up.count(), 0, "no UP after it: {err}");
    assert_eq!(downs(&world.env, "cloudflare").len(), 1);
    assert_eq!(backs(&world.env, "cloudflare"), 0);
    // The other target of the session stays up and its calls run.
    let key = json!({"key": "SHOP-1"});
    assert_eq!(mcp_call(&world, &kinds, "jira", key.clone()).await, ok(key));
    assert!(downs(&world.env, "jira").is_empty());
    assert_eq!(record(&world.env, 1)["state"], "up");
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn later_calls_are_refused_at_once_and_nothing_is_sent() {
    let cloudflare = serve().await;
    let world = made(
        &json!({"mcp": [remote("cloudflare", &cloudflare.server, json!({}))]}),
        &[(CF, GOOD)],
    );
    let kinds = kinds(vec![]);
    let run = begin(&world, &kinds).await;
    cloudflare.refuse();
    assert_eq!(
        mcp_call(&world, &kinds, "cloudflare", json!({})).await,
        met_refusal("cloudflare")
    );
    let sent = cloudflare.server.requests().len();
    let calls = entries(&world.env, "call").len();
    let shop = json!({"key": "SHOP-2"});
    assert_eq!(
        mcp_call(&world, &kinds, "cloudflare", shop).await,
        refused_at_once("cloudflare", "mcp")
    );
    assert_eq!(cloudflare.server.requests().len(), sent);
    let added = entries(&world.env, "call").split_off(calls);
    let of = |e: &Value| [&e["decision"], &e["short"], &e["reason"], &e["target"]].map(js::to_text);
    assert_eq!(
        added.iter().map(of).collect::<Vec<_>>(),
        [["refused", "target down", TOKEN_REFUSED, "cloudflare"].map(str::to_owned)]
    );
    // A call that no rule allows is still refused by its rule first.
    let args = json!({"target": "cloudflare", "tool": "tool_2", "arguments": {}});
    let (failed, said) = call(&world.env, &kinds, "mcp_call", args).await;
    assert!(
        failed && said.starts_with("REFUSED (mcp cloudflare): no rule allows tool_2"),
        "{said}"
    );
    assert_eq!(cloudflare.server.requests().len(), sent);
    let started = entries(&world.env, "call_start");
    assert!(!started.iter().any(|e| e["request"]["arguments"]["key"] == "SHOP-2"));
    until("the refused call in the live lines", || {
        rows(&run.out.text())
            .iter()
            .any(|row| row.contains("mcp cloudflare DENIED"))
    })
    .await;
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn session_json_after_the_refusal_has_state_down_and_the_reason_and_the_rest_as_before() {
    let (cloudflare, jira) = (serve().await, serve().await);
    let inventory = json!({"mcp": [remote("cloudflare", &cloudflare.server, json!({})),
        remote("jira", &jira.server, json!({"tokenEnv": JIRA}))]});
    let world = made(&inventory, &[(CF, GOOD), (JIRA, GOOD)]);
    let kinds = kinds(vec![]);
    let run = begin(&world, &kinds).await;
    let before = world.session().expect("the session");
    assert_eq!(before["targets"][0]["state"], "up");
    assert!(before["targets"][0].get("reason").is_none());
    let tools_file = world.state("session/mcp-tools.json");
    let tools = std::fs::read_to_string(&tools_file).expect("the tools");
    cloudflare.refuse();
    mcp_call(&world, &kinds, "cloudflare", json!({})).await;
    let mut expected = before.clone();
    expected["targets"][0]["state"] = "down".into();
    expected["targets"][0]["reason"] = TOKEN_REFUSED.into();
    assert_eq!(world.session().expect("the session"), expected);
    assert_eq!(std::fs::read_to_string(&tools_file).expect("the tools"), tools);
    // ksproxy mcp still matches mcp-tools.json to the session: the tool of the other target is called by its own name.
    let key = json!({"key": "SHOP-3"});
    assert_eq!(call(&world.env, &kinds, "jira__tool_1", key.clone()).await, ok(key));
    let (_, listed) = call(&world.env, &kinds, "list_targets", json!({})).await;
    let listed = js::parse(&listed).expect("JSON");
    let states: Vec<String> = listed["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .map(|t| format!("{} {}", js::to_text(&t["name"]), js::to_text(&t["state"])))
        .collect();
    assert_eq!(states, ["cloudflare down", "jira up"]);
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ping_that_meets_the_refusal_gives_one_down_line_also_after_another_reason() {
    let (cloudflare, jira) = (serve().await, serve().await);
    let inventory = json!({"mcp": [remote("cloudflare", &cloudflare.server, json!({})),
        remote("jira", &jira.server, json!({"tokenEnv": JIRA}))]});
    let world = made(&inventory, &[(CF, GOOD), (JIRA, GOOD)]);
    let kinds = kinds(vec![]);
    let run = begin(&world, &kinds).await;
    // First the server fails: a ping that is not answered makes the target down for that reason.
    cloudflare.server.set("status", 503.into());
    until("the DOWN line of the failed ping", || {
        downs(&world.env, "cloudflare").len() == 1
    })
    .await;
    assert_eq!(
        downs(&world.env, "cloudflare"),
        ["the MCP server answered server/discover with HTTP 503"]
    );
    // Then the server refuses the token: the reason changed, so one more DOWN line says it.
    cloudflare.refuse();
    cloudflare.server.set("status", Value::Null);
    until("the DOWN line of the refusal", || {
        downs(&world.env, "cloudflare").len() == 2
    })
    .await;
    assert_eq!(downs(&world.env, "cloudflare")[1], TOKEN_REFUSED);
    let sent = cloudflare.server.requests().len();
    rounds(&jira, 3).await;
    assert_eq!(cloudflare.server.requests().len(), sent, "no ping after the refusal");
    assert_eq!(downs(&world.env, "cloudflare").len(), 2);
    assert_eq!(backs(&world.env, "cloudflare"), 0);
    assert_eq!(count(&run.err.text(), refused_row), 1);
    assert_eq!(
        mcp_call(&world, &kinds, "cloudflare", json!({})).await,
        refused_at_once("cloudflare", "mcp")
    );
    assert_eq!(record(&world.env, 0)["reason"], TOKEN_REFUSED);
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_basic_login_answered_401_after_the_open_is_refused_with_the_same_reason() {
    let server = mcp::McpHttp::new(json!({"tools": tools()})).await;
    let more = json!({"login": "basic", "userEnv": USER});
    let world = made(
        &json!({"mcp": [remote("cloudflare", &server, more)]}),
        &[(CF, GOOD), (USER, "someone@example.com")],
    );
    let kinds = kinds(vec![]);
    let run = begin(&world, &kinds).await;
    server.set("status", 401.into());
    assert_eq!(
        mcp_call(&world, &kinds, "cloudflare", json!({})).await,
        met_refusal("cloudflare")
    );
    assert_eq!(downs(&world.env, "cloudflare"), [TOKEN_REFUSED]);
    assert_eq!(
        mcp_call(&world, &kinds, "cloudflare", json!({})).await,
        refused_at_once("cloudflare", "mcp")
    );
    assert_eq!(record(&world.env, 0)["state"], "down");
    stop(run).await;
}

fn stand(name: &str) -> String {
    format!("{}/../secrets/tests/cases/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_asked_or_run_again_for_a_token_from_a_command_a_typed_answer_or_the_store() {
    let (server, jira) = (serve().await, serve().await);
    let made_folder = fake::Folder::new();
    let ran = made_folder.at("command-ran");
    let command = made_folder.script(
        "secret-command",
        &format!("#!/bin/sh\n: > '{ran}'\nprintf '%s' {GOOD}\n"),
    );
    let targets = json!([
        remote("cloudflare", &server.server, json!({})),
        remote("typed1", &server.server, json!({"tokenEnv": TYPED})),
        remote("stored1", &server.server, json!({"tokenEnv": STORED})),
        remote("jira", &jira.server, json!({"tokenEnv": JIRA})),
    ]);
    let inventory = json!({"mcp": targets, "secrets": {(CF): {"command": [command]}}});
    let mut world = made(&inventory, &[(JIRA, GOOD)]);
    // The store is the keychain, played by the stand-ins of the secret programs.
    let chain = world.folder.at("keychain");
    std::fs::create_dir_all(&chain).expect("the folder");
    for (name, value) in [
        ("KSPROXY_SECRET_TOOL", stand("fake-secret-tool.sh")),
        ("KSPROXY_SECURITY", stand("fake-security.sh")),
        ("FAKE_KEYCHAIN", chain),
        ("DBUS_SESSION_BUS_ADDRESS", BUS.to_owned()),
    ] {
        world.env.insert(name.into(), value);
    }
    let owner = Tty::new(true);
    let store = || {
        let terminal = owner.terminal(Arc::new(support::Kept::default()), signals());
        let settings = ksp_secrets::vault_access::Settings {
            platform: if cfg!(target_os = "macos") { "darwin" } else { "linux" },
            ..Default::default()
        };
        ksp_secrets::vault_access::VaultAccess::with(world.env.clone(), terminal, settings).expect("a store")
    };
    store().write("secret", STORED, &GOOD.into()).await.expect("written");
    let tty = Tty::new(true);
    tty.types(&format!("{GOOD}\r"));
    let kinds = kinds(vec![]);
    let used = tty.clone();
    let run = begin_with(&world, &kinds, move |host| {
        host.terminal = Some(used.terminal(host.io.stderr.clone(), host.signals.clone()));
    })
    .await;
    // The command ran once and the question was asked once.
    assert!(std::fs::metadata(&ran).is_ok());
    std::fs::remove_file(&ran).expect("removed");
    let question = "TYPED_TOKEN for typed1 (hidden, Enter to skip): ";
    assert_eq!(run.err.text().matches("(hidden, Enter to skip)").count(), 1);
    assert!(run.err.text().contains(question), "{}", run.err.text());
    let asked = tty.raws.load(Ordering::SeqCst);
    server.refuse();
    let names = ["cloudflare", "typed1", "stored1"];
    for name in names {
        assert_eq!(mcp_call(&world, &kinds, name, json!({})).await, met_refusal(name));
    }
    let sent = server.server.requests().len();
    rounds(&jira, 3).await;
    for name in names {
        assert_eq!(
            mcp_call(&world, &kinds, name, json!({})).await,
            refused_at_once(name, "mcp")
        );
        assert_eq!(downs(&world.env, name), [TOKEN_REFUSED]);
    }
    assert_eq!(server.server.requests().len(), sent);
    assert!(std::fs::metadata(&ran).is_err(), "the command did not run again");
    assert_eq!(tty.raws.load(Ordering::SeqCst), asked, "nothing was asked again");
    assert_eq!(run.err.text().matches("(hidden, Enter to skip)").count(), 1);
    stop(run).await;
    // Nothing was sent at close either: no request of a refused target leaves the process.
    assert_eq!(server.server.requests().len(), sent);
}

fn signals() -> ksp_start::signals::ProcessSignals {
    ksp_start::signals::ProcessSignals::listen().expect("listen")
}

#[tokio::test(flavor = "multi_thread")]
async fn no_line_record_or_answer_holds_the_token_or_the_name_of_its_variable() {
    let cloudflare = serve().await;
    let world = made(
        &json!({"mcp": [remote("cloudflare", &cloudflare.server, json!({}))]}),
        &[(CF, GOOD)],
    );
    let kinds = kinds(vec![]);
    let run = begin(&world, &kinds).await;
    cloudflare.refuse();
    let first = mcp_call(&world, &kinds, "cloudflare", json!({})).await.1;
    let second = mcp_call(&world, &kinds, "cloudflare", json!({})).await.1;
    let session = std::fs::read_to_string(world.state("session/session.json")).expect("the session");
    let (out, err) = stop(run).await;
    let down_lines: Vec<&str> = err.lines().filter(|line| line.contains("DOWN")).collect();
    let entries_of = |event: &str| entries(&world.env, event).iter().map(js::stringify).collect::<String>();
    let record = js::parse(&session).expect("JSON")["targets"][0].clone();
    // The record names the variable in tokenEnv, as it always did; its state and reason name nothing of it.
    let texts = [
        first,
        second,
        down_lines.join("\n"),
        entries_of("target_down"),
        entries_of("call"),
        format!("{} {}", record["state"], record["reason"]),
    ];
    for text in texts {
        assert!(!text.contains(GOOD) && !text.contains(CF), "{text}");
    }
    let log = std::fs::read_to_string(world.state("logs/audit.log")).expect("the log");
    for text in [session, err, out, log] {
        assert!(!text.contains(GOOD));
    }
}

fn pings_of(steer: &Steer, name: &str) -> usize {
    lock(&steer.probes).iter().filter(|each| *each == name).count()
}

fn tell(steer: &Steer, name: &str, reason: &str) {
    let told = lock(&steer.told).get(name).cloned().expect("opened");
    told(reason);
}

fn rfs_inventory(names: &[&str]) -> Value {
    let targets: Vec<Value> = names
        .iter()
        .map(|name| json!({"name": name, "allow": ["ping"]}))
        .collect();
    json!({"rfs": targets})
}

async fn ping(world: &World, kinds: &Kinds, name: &str) -> (bool, String) {
    let args = json!({"target": name, "command": "ping"});
    call(&world.env, kinds, "rfs_call", args).await
}

fn states(world: &World) -> Vec<String> {
    let session = world.session().expect("the session");
    session["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .map(|t| {
            let reason = t.get("reason").map(js::to_text).unwrap_or_default();
            format!("{} {} {reason}", js::to_text(&t["name"]), js::to_text(&t["state"]))
        })
        .collect()
}

fn position(world: &World, event: &str, name: Option<&str>) -> usize {
    let found = world
        .log()
        .iter()
        .position(|e| e["event"] == event && name.is_none_or(|name| e["target"] == name));
    found.unwrap_or_else(|| panic!("no {event}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_before_the_session_is_kept_and_it_comes_once() {
    let steer = Arc::new(Steer::default());
    let kinds = kinds(vec![Arc::new(rfs!("rfs", steer.clone()))]);
    let world = made(&rfs_inventory(&["early", "odd", "gone", "plain"]), &[]);
    let run = begin(&world, &kinds).await;
    assert_eq!(
        states(&world),
        [
            format!("early down {TOKEN_REFUSED}"),
            "odd up ".into(),
            "plain up ".into()
        ]
    );
    let session = world.session().expect("the session");
    let started = entries(&world.env, "session_start")[0]["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .map(|t| format!("{} {}", js::to_text(&t["name"]), js::to_text(&t["state"])))
        .collect::<Vec<_>>();
    assert_eq!(started, ["early down", "odd up", "plain up"]);
    assert_eq!(downs(&world.env, "early"), [TOKEN_REFUSED]);
    assert!(
        position(&world, "target_down", Some("early")) > position(&world, "session_start", None),
        "the DOWN line of a refusal kept before the session comes after its start"
    );
    assert!(
        has_row(&run.err.text(), "rfs SKIPPED gone it went away"),
        "{}",
        run.err.text()
    );
    // A target whose open failed, a reason outside the list, and a second refusal change nothing.
    tell(&steer, "gone", TOKEN_REFUSED);
    tell(&steer, "odd", "the server is tired");
    tell(&steer, "early", LOGIN_ENDED);
    assert_eq!(world.session().expect("the session"), session);
    assert!(downs(&world.env, "gone").is_empty() && downs(&world.env, "odd").is_empty());
    assert_eq!(downs(&world.env, "early").len(), 1);
    assert_eq!(ping(&world, &kinds, "early").await, refused_at_once("early", "rfs"));
    let calls = entries(&world.env, "call");
    let of: Vec<[String; 2]> = calls
        .iter()
        .map(|e| [&e["short"], &e["reason"]].map(js::to_text))
        .collect();
    assert_eq!(of, [["target down", TOKEN_REFUSED].map(str::to_owned)]);
    assert!(!ping(&world, &kinds, "odd").await.0);
    // A refusal told while the probe answers up: one DOWN line, and no UP for that probe or any later round.
    *lock(&steer.refuse_at_probe) = Some("plain".into());
    until("the DOWN line of plain", || downs(&world.env, "plain").len() == 1).await;
    let plain_probes = pings_of(&steer, "plain");
    let want = pings_of(&steer, "odd") + 3;
    until("three more health rounds", || pings_of(&steer, "odd") >= want).await;
    assert_eq!(downs(&world.env, "plain"), [TOKEN_REFUSED]);
    assert_eq!(backs(&world.env, "plain") + backs(&world.env, "early"), 0);
    assert_eq!(
        pings_of(&steer, "plain"),
        plain_probes,
        "a refused target is passed over"
    );
    assert_eq!(pings_of(&steer, "early"), 0);
    assert_eq!(record(&world.env, 2)["reason"], TOKEN_REFUSED);
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_after_the_stop_writes_no_line_and_no_file() {
    let steer = Arc::new(Steer::default());
    let kinds = kinds(vec![Arc::new(rfs!("rfs", steer.clone()))]);
    let world = made(&rfs_inventory(&["late"]), &[]);
    let run = begin(&world, &kinds).await;
    run.signals.send(Signal::Interrupt);
    until("the stop to begin", || {
        !entries(&world.env, "session_closing").is_empty()
    })
    .await;
    tell(&steer, "late", TOKEN_REFUSED);
    let (code, _, err) = run.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(downs(&world.env, "late").is_empty());
    assert!(!err.contains("DOWN"), "{err}");
    assert!(world.session().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_while_the_session_is_written_makes_record_file_and_one_down_line_agree() {
    let steer = Arc::new(Steer::default());
    let kinds = kinds(vec![Arc::new(rfs!("rfs", steer.clone()))]);
    let world = made(&rfs_inventory(&["atfiles", "plain"]), &[]);
    let run = begin(&world, &kinds).await;
    assert_eq!(
        states(&world),
        [format!("atfiles down {TOKEN_REFUSED}"), "plain up ".into()]
    );
    assert_eq!(downs(&world.env, "atfiles"), [TOKEN_REFUSED]);
    assert!(position(&world, "target_down", Some("atfiles")) > position(&world, "session_start", None));
    let row = format!("rfs atfiles DOWN {TOKEN_REFUSED}");
    // The row comes by the follower of the log, a moment after the start is ready.
    until("the DOWN row", || count(&run.err.text(), |line| line == row) > 0).await;
    assert_eq!(count(&run.err.text(), |line| line == row), 1, "{}", run.err.text());
    assert_eq!(ping(&world, &kinds, "atfiles").await, refused_at_once("atfiles", "rfs"));
    until("three health rounds", || pings_of(&steer, "plain") >= 3).await;
    assert_eq!(pings_of(&steer, "atfiles"), 0);
    assert_eq!(backs(&world.env, "atfiles"), 0);
    assert_eq!(downs(&world.env, "atfiles").len(), 1);
    stop(run).await;
}

// --- test/refused-many.test.js ---

struct Many {
    world: World,
    steer: Arc<Steer>,
    gate: watch::Sender<bool>,
    run: Term,
}

// shop with the targets early and later of rfm, ops with one of gte, whose open waits for the gate.
fn many() -> Many {
    let steer = Arc::new(Steer::default());
    let gate = watch::Sender::new(false);
    let mut early = rfs!("rfm", steer.clone());
    early.once = true;
    let mut gated = rfs!("gte", steer.clone());
    gated.gate = Some(gate.clone());
    let kinds = kinds(vec![Arc::new(early), Arc::new(gated)]);
    let world = made(&json!({}), &[]);
    project(
        &world,
        "shop",
        &json!({"rfm": [{"name": "early", "allow": ["ping"]}, {"name": "later", "allow": ["ping"]}]}),
    );
    project(&world, "ops", &json!({"gte": [{"name": "g1", "allow": ["ping"]}]}));
    let names = [Some("shop"), Some("ops")];
    let run = launch_many(&world.env, &names, false, all(), plain(), move |host: &mut Host, _| {
        host.kinds = kinds;
        host.limits.follow = Duration::from_millis(50);
    });
    Many {
        world,
        steer,
        gate,
        run,
    }
}

impl Many {
    fn shop(&self) -> Env {
        paths::with_project(&self.world.env, Some("shop"))
    }

    // shop is live once its session has started: its session_start entry is in the log.
    async fn shop_live(&self) {
        let shop = self.shop();
        until("shop to be live", || {
            !entries(&shop, "session_start").is_empty() && lock(&self.steer.told).contains_key("later")
        })
        .await;
    }
}

// The lines of the screen that hold the name and DOWN.
fn down_rows(text: &str, name: &str) -> usize {
    let holds = |line: &str| line.contains(name) && line.split(' ').any(|word| word == "DOWN");
    text.lines().filter(|line| holds(line)).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_during_the_wait_for_the_other_projects_gets_one_down_line() {
    let many = many();
    many.shop_live().await;
    let shop = many.shop();
    tell(&many.steer, "later", TOKEN_REFUSED);
    until("the DOWN entry of later", || downs(&shop, "later").len() == 1).await;
    many.gate.send_replace(true);
    many.run.shows("[ops] Leave this running").await;
    many.run.shows("[shop] Leave this running").await;
    assert_eq!(downs(&shop, "later").len(), 1);
    assert_eq!(downs(&shop, "early").len(), 1);
    let (code, out, err) = many.run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    let screen = format!("{err}{out}");
    assert_eq!(down_rows(&screen, "later"), 1, "{screen}");
    assert_eq!(down_rows(&screen, "early"), 1, "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_kept_from_the_open_is_in_the_log_also_when_a_stop_comes_during_the_wait() {
    let many = many();
    many.shop_live().await;
    let shop = many.shop();
    many.run.signals.send(Signal::Interrupt);
    many.gate.send_replace(true);
    let (code, _, err) = many.run.ended().await;
    assert_eq!(code, Ok(0), "{err}");
    assert_eq!(downs(&shop, "early"), [TOKEN_REFUSED]);
    assert_eq!(down_rows(&err, "early"), 0, "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_asked_during_the_wait_waits_so_the_down_line_comes_before_it() {
    let many = many();
    many.shop_live().await;
    let shop = many.shop();
    let socket = paths::control_socket_path(&shop).expect("the socket");
    until("the control socket of shop", || {
        std::os::unix::net::UnixStream::connect(&socket).is_ok()
    })
    .await;
    let asked = tokio::spawn(async move { ksp_wire::control::ask_control(&socket, "early", |_| true).await });
    many.gate.send_replace(true);
    assert_eq!(asked.await.expect("asked"), ksp_wire::control::Asked::End(true));
    // The entry of the refusal is in the log once; on the screen its DOWN line comes before the UP of the reconnect.
    assert_eq!(downs(&shop, "early").len(), 1);
    until("the UP of the reconnect", || {
        many.run
            .err
            .text()
            .lines()
            .filter(|line| line.contains("early"))
            .count()
            >= 3
    })
    .await;
    let (code, _, err) = many.run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    let lines: Vec<&str> = err.lines().filter(|line| line.contains("early")).collect();
    let down = lines.iter().position(|line| line.split(' ').any(|word| word == "DOWN"));
    let up = lines.iter().rposition(|line| line.split(' ').any(|word| word == "UP"));
    assert!(down.is_some() && up > down, "{lines:?}");
}
