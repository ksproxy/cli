//! test/start-sources.test.js: start and a start of several projects with the four sources of a secret: a variable, a
//! command of the inventory, the store and one hidden question. The terminal is a fake one, the keychain programs are
//! the stand-ins, and the state folder is a folder of the test.
//!
//! The cases under `passphrase` are Linux only: they are about a store that a passphrase locks, and a Mac keeps its
//! secrets in the keychain, which has none. The others run on both.
//!
//! Not here: the cases of `doctor`, which is a command of the part commands.

// Some cases run on Linux alone, and what only they use is unused elsewhere.
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]

#[path = "support/fake.rs"]
mod fake;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;
#[path = "reconnect_support/tty.rs"]
mod tty;

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ksp_base::checks::Checked;
use ksp_base::traits::{
    Boxed, CheckCtx, CloseLimit, Decided, Detail, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, RecordCtx, Secrets,
    Tool, ValidateCtx,
};
use ksp_base::{Env, Object, js, paths};
use ksp_secrets::vault_access::{Numbers, Settings, VaultAccess};
use ksp_start::input::Input;
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::start::{Host, StartOptions};
use serde_json::{Value, json};
use tokio::sync::watch;

use said_support::*;
use session::{Running, World};
use term::{Term, launch_many, plain, project};
use tty::Tty;

const PASS: &str = "a-made-up-passphrase";
const CF: &str = "CLOUDFLARE_API_TOKEN";
const JIRA: &str = "JIRA_TOKEN";
const BUS: &str = "unix:path=/run/user/1000/bus";

// The command of the inventory, as test/fixtures/fake-secret-cmd.js, steered by its environment.
const COMMAND: &str = r#"#!/bin/sh
[ -n "$FAKE_SECRET_PID_FILE" ] && { printf '%s' "$$" > "$FAKE_SECRET_PID_FILE.part"; mv "$FAKE_SECRET_PID_FILE.part" "$FAKE_SECRET_PID_FILE"; }
[ -n "$FAKE_SECRET_ENV_FILE" ] && env > "$FAKE_SECRET_ENV_FILE"
printf '%s' "$FAKE_SECRET_OUT"
echo asked >&2
[ -n "$FAKE_SECRET_SLEEP" ] && exec sleep "$FAKE_SECRET_SLEEP"
exit "${FAKE_SECRET_EXIT:-0}"
"#;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn question(name: &str, about: &str, label: &str) -> String {
    format!("{label}{name} for {about} (hidden, Enter to skip): ")
}

// --- The test kinds ---

/// What the test keeps of the kinds `gate` and `lag`.
struct Control {
    opens: Mutex<Vec<String>>,
    /// The names that wait in their open, and how many releases there were.
    slow_waits: Mutex<usize>,
    slow: watch::Sender<usize>,
    lag_waits: Mutex<usize>,
    lag: watch::Sender<usize>,
    /// The open of a `lag` target waits while it is false.
    lag_begins: watch::Sender<bool>,
}

impl Default for Control {
    fn default() -> Control {
        Control {
            opens: Mutex::default(),
            slow_waits: Mutex::default(),
            slow: watch::Sender::new(0),
            lag_waits: Mutex::default(),
            lag: watch::Sender::new(0),
            lag_begins: watch::Sender::new(true),
        }
    }
}

impl Control {
    fn opened(&self) -> Vec<String> {
        lock(&self.opens).clone()
    }

    fn sorted(&self) -> Vec<String> {
        let mut opens = self.opened();
        opens.sort();
        opens
    }

    fn release_slow(&self) {
        self.slow.send_modify(|n| *n += 1);
    }
}

/// `gate`: its open takes only a secret that begins with good-; a name that begins with warn opens with a WARN, one
/// that begins with slow waits in its open. `lag`: its close waits until it is let.
struct Gate {
    lag: bool,
    control: Arc<Control>,
}

fn text(object: &Object, key: &str) -> String {
    object.get(key).map(js::to_text).unwrap_or_default()
}

async fn released(sender: &watch::Sender<usize>, waits: &Mutex<usize>, most: Duration) {
    let mut released = sender.subscribe();
    let before = *released.borrow();
    *lock(waits) += 1;
    let _ = tokio::time::timeout(most, released.wait_for(|n| *n > before)).await;
}

impl Kind for Gate {
    fn names(&self) -> &'static Names {
        if self.lag {
            &Names {
                key: "lag",
                flag: None,
                label: "lag",
                word: "lag",
                noun: "lag target",
                count_noun: "lag target(s)",
            }
        } else {
            &Names {
                key: "gate",
                flag: None,
                label: "gate",
                word: "gate",
                noun: "gate target",
                count_noun: "gate target(s)",
            }
        }
    }
    fn tool(&self) -> &'static Tool {
        if self.lag {
            &Tool {
                name: "lag_call",
                name_key: "target",
                detail_key: "command",
                detail: Detail::Text,
            }
        } else {
            &Tool {
                name: "gate_call",
                name_key: "target",
                detail_key: "command",
                detail: Detail::Text,
            }
        }
    }
    fn definition(&self) -> Value {
        json!({"name": self.tool().name, "description": "A test object.", "inputSchema": {"type": "object"}})
    }
    fn tool_bullet(&self) -> &'static str {
        "- reach a test object."
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, _: &str, _: &mut ValidateCtx<'_>) -> Checked<Object> {
        let mut target = entry.clone();
        target.insert("kind".into(), self.names().key.into());
        target.entry("description").or_insert_with(|| "".into());
        Ok(target)
    }
    fn secrets(&self, target: &Object) -> Secrets {
        Secrets {
            env: target.get("tokenEnv").map(js::to_text).into_iter().collect(),
            ..Secrets::default()
        }
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        "a live object".to_owned()
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            let name = text(target, "name");
            if self.lag {
                let mut begins = self.control.lag_begins.subscribe();
                let _ = begins.wait_for(|begins| *begins).await;
            }
            if name.starts_with("slow") {
                released(&self.control.slow, &self.control.slow_waits, Duration::from_secs(60)).await;
            }
            // As in Node, the opens are those of `gate`.
            if !self.lag {
                lock(&self.control.opens).push(name.clone());
            }
            let value = match target.get("tokenEnv") {
                None => Some("good-none".to_owned()),
                Some(env) => ctx.secrets.get(&js::to_text(env)).cloned(),
            };
            if !value.unwrap_or_default().starts_with("good-") {
                return Err(OpenFailed::from("the token was refused".to_owned()));
            }
            Ok(Opened {
                target: target.clone(),
                warn: name
                    .starts_with("warn")
                    .then(|| "the service answered slowly".to_owned()),
                ..Opened::default()
            })
        })
    }
    fn close_limit(&self) -> Option<CloseLimit> {
        self.lag.then_some(CloseLimit {
            name: "lagCloseMs",
            limit: Duration::from_secs(5),
        })
    }
    fn close<'a>(&'a self, _: &'a Opened, _: &'a Env) -> Boxed<'a, ()> {
        Box::pin(async move {
            if self.lag {
                released(&self.control.lag, &self.control.lag_waits, Duration::from_secs(5)).await;
            }
        })
    }
    fn record(&self, opened: &Opened, _: &RecordCtx<'_>) -> Object {
        let mut record = Object::new();
        record.insert("kind".into(), self.names().key.into());
        for key in ["name", "description", "allow"] {
            record.insert(key.into(), opened.target.get(key).cloned().unwrap_or(Value::Null));
        }
        record.insert("state".into(), "up".into());
        record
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
    fn decide(&self, _: &Object, _: &Value, _: &Env) -> Decided {
        let why = "no calls".to_owned();
        ksp_base::allowlist::AllowError {
            message: why.clone(),
            short: why,
            at: None,
        }
        .into()
    }
    fn probe<'a>(&'a self, _: &'a Object, _: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        Box::pin(async { Some("up".to_owned()) })
    }
    fn agent_section(&self, target: &Object) -> String {
        format!("### {} target `{}`", self.names().key, text(target, "name"))
    }
}

// --- The world and the terminal ---

/// What is typed at a question.
#[derive(Clone, Copy)]
// The cases of Linux use the last two.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
enum Answer {
    Types(&'static str),
    CtrlC,
    Sends(Signal),
}

use Answer::{Sends, Types};

struct Made {
    world: World,
    control: Arc<Control>,
    kinds: Arc<Kinds>,
    command: String,
}

fn gate_target(name: &str, token_env: Option<&str>) -> Value {
    let mut target = json!({"name": name, "allow": ["ping"]});
    if let Some(env) = token_env {
        target["tokenEnv"] = env.into();
    }
    target
}

fn stand(name: &str) -> String {
    format!("{}/../secrets/tests/cases/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// A world with the keychain stand-ins and no inventory yet; no session bus, so a store made on Linux asks for a
/// passphrase.
fn made(vars: &[(&str, &str)]) -> Made {
    let mut world = world(json!({}));
    echo_ssh(&mut world);
    let chain = world.folder.at("keychain");
    std::fs::create_dir_all(&chain).expect("the folder");
    let command = world.folder.script("secret-command", COMMAND);
    for (name, value) in [
        ("KSPROXY_SECRET_TOOL", stand("fake-secret-tool.sh")),
        ("KSPROXY_SECURITY", stand("fake-security.sh")),
        ("FAKE_KEYCHAIN", chain),
    ] {
        world.env.insert(name.into(), value);
    }
    for (name, value) in vars {
        world.env.insert((*name).into(), (*value).into());
    }
    let control = Arc::new(Control::default());
    let kinds = kinds_with(vec![
        Arc::new(Gate {
            lag: false,
            control: control.clone(),
        }),
        Arc::new(Gate {
            lag: true,
            control: control.clone(),
        }),
    ]);
    Made {
        world,
        control,
        kinds,
        command,
    }
}

/// The terminal of a test: what was asked and typed, in order, and the answers still to give.
struct Typing {
    tty: Arc<Tty>,
    events: Arc<Mutex<Vec<String>>>,
    answers: Arc<Mutex<VecDeque<Answer>>>,
}

fn typing(answers: &[Answer]) -> Typing {
    Typing {
        tty: Tty::new(true),
        events: Arc::default(),
        answers: Arc::new(Mutex::new(answers.iter().copied().collect())),
    }
}

fn is_question(text: &str) -> bool {
    text.ends_with("(hidden): ") || text.ends_with("(hidden, Enter to skip): ")
}

impl Typing {
    // Answers each question with the next answer, typed a moment later.
    fn listen(&self, signals: ProcessSignals) {
        let (events, answers) = (self.events.clone(), self.answers.clone());
        let tty = Arc::downgrade(&self.tty);
        *lock(&self.tty.on_write) = Some(Box::new(move |text: &str| {
            if !is_question(text) {
                return;
            }
            lock(&events).push(format!("asked {text}"));
            let answer = lock(&answers).pop_front();
            if answer.is_none() {
                lock(&events).push(format!("extra {text}"));
            }
            let (events, tty, signals, text) = (events.clone(), tty.clone(), signals.clone(), text.to_owned());
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                let Some(tty) = tty.upgrade() else { return };
                lock(&events).push(format!("typed {text}"));
                match answer {
                    Some(Types(value)) => tty.types(&format!("{value}\r")),
                    None => tty.types("\r"),
                    Some(Answer::CtrlC) => tty.types("\u{3}"),
                    Some(Sends(signal)) => signals.send(signal),
                }
            });
        }));
    }

    fn host(&self, host: &mut Host) {
        self.listen(host.signals.clone());
        host.terminal = Some(self.tty.terminal(host.io.stderr.clone(), host.signals.clone()));
    }

    fn asked(&self) -> Vec<String> {
        let events = lock(&self.events);
        let asked = events.iter().filter_map(|e| e.strip_prefix("asked "));
        asked.map(str::to_owned).collect()
    }

    fn events(&self) -> Vec<String> {
        lock(&self.events).clone()
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn raws(&self) -> usize {
        self.tty.raws.load(Ordering::SeqCst)
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn raw_off(&self) -> bool {
        !self.tty.raw.load(Ordering::SeqCst)
    }
}

fn all() -> StartOptions {
    StartOptions {
        all: true,
        ..StartOptions::default()
    }
}

impl Made {
    fn inventory(&self, mut inventory: Value) {
        // A command of the inventory is named by the word "command".
        if let Some(secrets) = inventory.get_mut("secrets").and_then(Value::as_object_mut) {
            for entry in secrets.values_mut() {
                entry["command"] = json!([self.command]);
            }
        }
        std::fs::write(self.world.folder.at("c/inventory.json"), js::stringify(&inventory)).expect("written");
    }

    fn project(&self, name: &str, mut inventory: Value) {
        if let Some(secrets) = inventory.get_mut("secrets").and_then(Value::as_object_mut) {
            for entry in secrets.values_mut() {
                entry["command"] = json!([self.command]);
            }
        }
        project(&self.world, name, &inventory);
    }

    // A store made by the test itself, with these values: a passphrase store, or one whose key the keychain keeps.
    async fn remember(&self, items: &[(&str, &str)], keychain: bool) {
        let tty = Tty::new(true);
        for _ in 0..8 {
            tty.types(&format!("{PASS}\r"));
        }
        let terminal = tty.terminal(
            Arc::new(support::Kept::default()),
            ProcessSignals::listen().expect("listen"),
        );
        let mut env = self.world.env.clone();
        if keychain {
            env.insert("DBUS_SESSION_BUS_ADDRESS".into(), BUS.into());
        }
        let settings = Settings {
            platform: if cfg!(target_os = "macos") { "darwin" } else { "linux" },
            scrypt: Numbers { n: 1024, r: 8, p: 1 },
            ..Settings::default()
        };
        let store = VaultAccess::with(env, terminal, settings).expect("a store");
        for (name, value) in items {
            store.write("secret", name, &(*value).into()).await.expect("written");
        }
    }

    fn vault(&self) -> String {
        self.world.state("vault")
    }

    // The files of remembered values: every file of the store but key.json; on a keychain store, its items.
    fn stored(&self) -> usize {
        let entries = std::fs::read_dir(self.vault()).into_iter().flatten().flatten();
        entries.filter(|e| e.file_name() != "key.json").count()
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn keychain_calls(&self) -> usize {
        let log = self.world.folder.at("keychain/log");
        std::fs::read_to_string(log).unwrap_or_default().lines().count()
    }

    fn run(&self, options: StartOptions, typing: Option<&Typing>) -> Running {
        let kinds = self.kinds.clone();
        session::run(&self.world.env, options, |host: &mut Host| {
            host.kinds = kinds;
            host.limits.follow = Duration::from_millis(50);
            if let Some(typing) = typing {
                typing.host(host);
            }
        })
    }

    fn many(&self, names: &[Option<&str>], every: bool, typing: Option<&Typing>) -> Term {
        let kinds = self.kinds.clone();
        launch_many(&self.world.env, names, every, all(), plain(), |host: &mut Host, _| {
            host.kinds = kinds;
            host.limits.follow = Duration::from_millis(50);
            if let Some(typing) = typing {
                typing.host(host);
            }
        })
    }

    fn command_pid(&self) -> Option<i32> {
        let text = std::fs::read_to_string(self.world.folder.at("cmd.pid")).ok()?;
        text.parse().ok()
    }

    fn with_pid_file(&mut self) {
        let file = self.world.folder.at("cmd.pid");
        self.world.env.insert("FAKE_SECRET_PID_FILE".into(), file);
    }

    fn with_env_file(&mut self) -> String {
        let file = self.world.folder.at("cmd-env");
        self.world.env.insert("FAKE_SECRET_ENV_FILE".into(), file.clone());
        file
    }
}

async fn ready_then_stop(run: Running) -> (String, String) {
    run.ready().await;
    let (code, out, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    (out, err)
}

async fn many_ready_then_stop(run: Term, names: &[&str]) -> (String, String) {
    for name in names {
        run.shows(&format!("[{name}] Leave this running")).await;
    }
    let (code, out, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    (out, err)
}

async fn over(run: Running, code: i32) -> (String, String) {
    let (got, out, err) = run.ended().await;
    assert_eq!(got, Ok(code), "{err}");
    (out, err)
}

async fn many_over(run: Term, code: i32) -> (String, String) {
    let (got, out, err) = run.ended().await;
    assert_eq!(got, Ok(code), "{err}");
    (out, err)
}

// A row of the table or a log line that is this, once the time is taken off.
fn gate_row(text: &str, status: &str, target: &str, said: &str) -> bool {
    has_row(text, &format!("gate {status} {target} {said}"))
}

fn closing(text: &str, project: &str, why: &str) -> bool {
    has_row(text, &format!("-- {project} CLOSING {why}"))
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn said_up_or_skipped(text: &str) -> bool {
    rows(text)
        .iter()
        .any(|row| row.contains(" UP ") || row.contains(" SKIPPED "))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_in_secrets_gives_the_value_and_a_failing_one_skips_the_target_with_its_text() {
    let mut made = made(&[("FAKE_SECRET_OUT", "good-value\n")]);
    made.inventory(json!({"gate": [gate_target("c1", Some(CF))], "secrets": {(CF): {}}}));
    let typed = typing(&[]);
    let (_, err) = ready_then_stop(made.run(all(), Some(&typed))).await;
    assert!(typed.events().is_empty());
    assert!(gate_row(&err, "UP", "c1", "1 rule"), "{err}");
    assert!(!err.contains("remembered"), "{err}");
    assert_eq!(made.stored(), 0);

    made.world.env.insert("FAKE_SECRET_EXIT".into(), "3".into());
    made.world.env.insert("FAKE_SECRET_OUT".into(), String::new());
    let typed = typing(&[]);
    let (_, err) = over(made.run(all(), Some(&typed)), 1).await;
    assert!(typed.events().is_empty());
    let why = format!("{CF}: the command failed (exit code 3)");
    assert!(gate_row(&err, "SKIPPED", "c1", &why), "{err}");
    assert!(std::fs::metadata(made.vault()).is_err(), "the store is not touched");
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_while_a_credential_command_runs_ends_start_and_no_target_is_opened() {
    let mut made = made(&[("FAKE_SECRET_SLEEP", "60"), (JIRA, "good-jira")]);
    made.with_pid_file();
    made.inventory(
        json!({"gate": [gate_target("c1", Some(CF)), gate_target("c2", Some(JIRA))],
        "secrets": {(CF): {}}}),
    );
    let typed = typing(&[]);
    let run = made.run(all(), Some(&typed));
    until("the command to run", || made.command_pid().is_some()).await;
    let pid = made.command_pid().expect("a pid");
    run.signals.send(Signal::Interrupt);
    let (_, err) = over(run, 0).await;
    assert!(closing(&err, "session", "Ctrl-C"), "{err}");
    assert!(!err.contains("SKIPPED"), "{err}");
    assert!(
        !rows(&err)
            .iter()
            .any(|row| row.contains("gate c2") || row.contains(" c2 ")),
        "{err}"
    );
    assert!(made.control.opened().is_empty());
    // SAFETY: kill with 0 only asks whether the process is there.
    until("the command to be stopped", || unsafe { libc::kill(pid, 0) } != 0).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_store_whose_keychain_cannot_be_reached_skips_only_the_targets_that_need_it() {
    let mut made = made(&[(JIRA, "good-jira")]);
    made.inventory(json!({"gate": [gate_target("s1", Some(CF)), gate_target("v1", Some(JIRA))]}));
    made.remember(&[(CF, "good-stored")], true).await;
    made.world.env.insert("DBUS_SESSION_BUS_ADDRESS".into(), BUS.into());
    made.world.env.insert("FAKE_KEYCHAIN_MODE".into(), "unreachable".into());
    let typed = typing(&[]);
    let (_, err) = ready_then_stop(made.run(all(), Some(&typed))).await;
    assert!(typed.events().is_empty(), "{:?}", typed.events());
    let why = ksp_secrets::vault_access::LOCKED_UNREACHABLE;
    assert!(gate_row(&err, "SKIPPED", "s1", why), "{err}");
    assert!(gate_row(&err, "UP", "v1", "1 rule"), "{err}");
}

// A start whose standard input is a terminal of its own, so that the question is asked by the terminal that the
// program makes itself; Ctrl-C is typed once the question is there.
async fn ctrl_c_typed_at_the_question(made: &Made) -> (String, String) {
    let (screen, side, _quiet) = support::terminal();
    // What is echoed is read, so that the terminal never fills.
    let mut echoed = screen.try_clone().expect("the terminal");
    std::thread::spawn(move || while matches!(echoed.read(&mut [0; 256]), Ok(1..)) {});
    let kinds = made.kinds.clone();
    let fd = side.as_raw_fd();
    let run = session::run(&made.world.env, all(), move |host| {
        host.kinds = kinds;
        host.input = Input::from_fd(fd);
    });
    until("the question", || is_question(&run.err.text())).await;
    (&screen).write_all(&[3]).expect("typed");
    over(run, 0).await
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_in_the_question_ends_start() {
    let asked = made(&[(JIRA, "good-jira")]);
    asked.inventory(json!({"gate": [gate_target("c1", Some(CF)), gate_target("c2", Some(JIRA))]}));
    let (_, err) = ctrl_c_typed_at_the_question(&asked).await;
    assert!(closing(&err, "session", "Ctrl-C"), "{err}");
    assert!(
        !err.contains("SKIPPED"),
        "the answer of the stop is not shown as a reason: {err}"
    );
    assert!(asked.control.opened().is_empty());

    // At the question of a reviewer key: no session is written, and the review service never starts.
    let review = review_made(json!({}), &[]);
    let (out, err) = ctrl_c_typed_at_the_question(&review).await;
    assert!(closing(&err, "session", "Ctrl-C"), "{err}");
    assert!(!err.contains("review is off"), "{err}");
    assert!(!out.contains("Leave this running"), "{out}");
    assert!(std::fs::metadata(review.review_socket()).is_err());
    assert!(review.world.session().is_none());
}

// An ssh target reviewed by r1, whose key is JIRA_TOKEN.
fn review_made(secrets: Value, vars: &[(&str, &str)]) -> Made {
    let mut made = made(vars);
    made.world.env.insert("DBUS_SESSION_BUS_ADDRESS".into(), BUS.into());
    made.inventory(
        json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"],
        "review": {"reviewer": "r1", "policy": "read only"}}],
        "reviewers": {"r1": {"baseUrl": "http://127.0.0.1:9/v1", "model": "test-model", "keyEnv": JIRA}},
        "secrets": secrets}),
    );
    made
}

impl Made {
    fn review_socket(&self) -> String {
        paths::review_socket_path(&self.world.env).expect("the socket")
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_reviewer_key_comes_from_a_command_a_failing_command_a_question_or_is_not_set() {
    let mut from_command = review_made(json!({(JIRA): {}}), &[("FAKE_SECRET_OUT", "jira-from-cmd")]);
    let run = from_command.run(all(), None);
    run.ready().await;
    assert!(std::fs::metadata(from_command.review_socket()).is_ok());
    assert_eq!(from_command.stored(), 0);
    let (_, err) = ready_then_stop(run).await;
    let reviewed = |row: &String| row.starts_with("ssh REVIEW web1 reviewer r1");
    assert!(rows(&err).iter().any(reviewed), "{err}");

    from_command.world.env.insert("FAKE_SECRET_EXIT".into(), "3".into());
    let (_, err) = ready_then_stop(from_command.run(all(), None)).await;
    let row = "ssh WARN web1 review is off: JIRA_TOKEN: the command failed (exit code 3)";
    assert!(has_row(&err, row), "{err}");
    assert!(std::fs::metadata(from_command.review_socket()).is_err());

    let typed_key = review_made(json!({}), &[]);
    let typed = typing(&[Types("jira-typed-key")]);
    let run = typed_key.run(all(), Some(&typed));
    run.ready().await;
    // Written to the store before the review service starts, so it is there once the session is ready.
    assert_eq!(typed_key.stored(), 1);
    let (_, err) = ready_then_stop(run).await;
    assert_eq!(typed.asked(), [question(JIRA, "the reviewer r1", "")]);
    assert!(err.contains("remembered JIRA_TOKEN\n"), "{err}");

    let unset = review_made(json!({}), &[]);
    let (_, err) = ready_then_stop(unset.run(all(), None)).await;
    assert!(
        has_row(&err, "ssh WARN web1 review is off: JIRA_TOKEN is not set"),
        "{err}"
    );
    assert!(std::fs::metadata(unset.review_socket()).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn two_projects_ask_one_at_a_time() {
    let mut made = made(&[]);
    made.world.env.insert("DBUS_SESSION_BUS_ADDRESS".into(), BUS.into());
    made.project("shop", json!({"gate": [gate_target("s1", Some(CF))]}));
    made.project("jira", json!({"gate": [gate_target("j1", Some(JIRA))]}));
    // Which project asks first is not said, and each answer opens either target.
    let typed = typing(&[Types("good-first"), Types("good-second")]);
    let run = made.many(&[Some("shop"), Some("jira")], false, Some(&typed));
    let (_, err) = many_ready_then_stop(run, &["shop", "jira"]).await;
    let prompts = typed.asked();
    let mut sorted = prompts.clone();
    sorted.sort();
    let mut want = vec![question(CF, "s1", "[shop] "), question(JIRA, "j1", "[jira] ")];
    want.sort();
    assert_eq!(sorted, want);
    // The second question is written only after the first answer was typed.
    let mut events = typed.events();
    events.retain(|e| !e.starts_with("extra"));
    assert_eq!(
        events,
        [
            format!("asked {}", prompts[0]),
            format!("typed {}", prompts[0]),
            format!("asked {}", prompts[1]),
            format!("typed {}", prompts[1]),
        ]
    );
    assert!(err.contains("[shop] remembered CLOUDFLARE_API_TOKEN\n"), "{err}");
    assert!(err.contains("[jira] remembered JIRA_TOKEN\n"), "{err}");
    assert_eq!(made.control.sorted(), ["j1", "s1"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_of_one_project_does_not_get_the_credential_variables_of_another() {
    let mut made = made(&[(JIRA, "good-jira"), ("FAKE_SECRET_OUT", "good-shop")]);
    let env_file = made.with_env_file();
    made.project(
        "shop",
        json!({"gate": [gate_target("s1", Some(CF))], "secrets": {(CF): {}}}),
    );
    made.project("jira", json!({"gate": [gate_target("j1", Some(JIRA))]}));
    let run = made.many(&[Some("shop"), Some("jira")], false, None);
    many_ready_then_stop(run, &["shop", "jira"]).await;
    let names = names_in(&env_file);
    assert!(names.contains(&"FAKE_SECRET_OUT".to_owned()), "{names:?}");
    assert!(!names.contains(&JIRA.to_owned()), "the credential of jira");
    assert_eq!(made.control.sorted(), ["j1", "s1"]);
}

// The names of the variables that a program wrote with `env`.
fn names_in(file: &str) -> Vec<String> {
    let text = std::fs::read_to_string(file).expect("the program ran");
    let lines = text.lines().filter_map(|line| line.split_once('='));
    lines.map(|(name, _)| name.to_owned()).collect()
}

async fn signal_at_a_reviewer_command(signal: Signal, reason: &str) {
    let mut made = made(&[("FAKE_SECRET_SLEEP", "60")]);
    made.with_pid_file();
    made.inventory(json!({"ssh": [
        {"name": "web1", "host": "web1.example.com", "allow": ["uptime"], "review": {"reviewer": "r1", "policy": "read only"}},
        {"name": "web2", "host": "web2.example.com", "allow": ["uptime"], "review": {"reviewer": "r2", "policy": "read only"}},
    ], "reviewers": {
        "r1": {"baseUrl": "http://127.0.0.1:9/v1", "model": "test-model", "keyEnv": "K1_TOKEN"},
        "r2": {"baseUrl": "http://127.0.0.1:9/v1", "model": "test-model", "keyEnv": "K2_TOKEN"},
    }, "secrets": {"K1_TOKEN": {}}}));
    made.remember(&[("K2_TOKEN", "k2-stored")], false).await;
    let typed = typing(&[]);
    let run = made.run(all(), Some(&typed));
    until("the command of K1_TOKEN to run", || made.command_pid().is_some()).await;
    run.signals.send(signal);
    let (_, err) = over(run, 0).await;
    assert!(typed.events().is_empty(), "no passphrase is asked after the stop");
    assert!(closing(&err, "session", reason), "{err}");
    let without_old: Vec<&str> = err.lines().filter(|line| !line.contains("is old")).collect();
    assert!(!without_old.join("\n").contains("K2_TOKEN"), "{err}");
    assert!(!err.contains("review is off"), "{err}");
    assert!(std::fs::metadata(made.review_socket()).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sigint_while_a_reviewer_key_command_runs_looks_up_no_other_reviewer_key() {
    signal_at_a_reviewer_command(Signal::Interrupt, "Ctrl-C").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sigterm_while_a_reviewer_key_command_runs_looks_up_no_other_reviewer_key() {
    signal_at_a_reviewer_command(Signal::Terminate, "terminated").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_of_one_project_gives_its_command_no_credential_variable_of_the_other_inventories() {
    let mut made = made(&[(JIRA, "good-jira"), ("FAKE_SECRET_OUT", "good-shop")]);
    let env_file = made.with_env_file();
    made.project(
        "shop",
        json!({"gate": [gate_target("s1", Some(CF))], "secrets": {(CF): {}}}),
    );
    made.project("jira", json!({"gate": [gate_target("j1", Some(JIRA))]}));
    // Files that cannot be read, are not JSON or are not a valid inventory name no variable, and the files after them
    // are still read.
    std::fs::create_dir_all(made.world.folder.at("c/projects/aaa.json")).expect("the folder");
    std::fs::write(made.world.folder.at("c/projects/bbb.json"), "{ not json").expect("written");
    made.project("broken", json!({"ssh": 5}));
    let env = paths::with_project(&made.world.env, Some("shop"));
    let kinds = made.kinds.clone();
    let run = session::run(&env, all(), move |host| host.kinds = kinds);
    ready_then_stop(run).await;
    let names = names_in(&env_file);
    assert!(names.contains(&"FAKE_SECRET_OUT".to_owned()), "{names:?}");
    assert!(!names.contains(&JIRA.to_owned()), "the credential of jira");
    assert_eq!(made.control.opened(), ["s1"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_whose_secrets_were_looked_up_while_the_stop_came_is_not_opened() {
    let mut made = made(&[("FAKE_SECRET_OUT", "good-jira"), ("FAKE_SECRET_SLEEP", "60")]);
    made.with_pid_file();
    made.inventory(json!({"gate": [gate_target("v1", Some(JIRA))], "secrets": {(JIRA): {}}}));
    let typed = typing(&[]);
    let run = made.run(all(), Some(&typed));
    until("the command to run", || made.command_pid().is_some()).await;
    assert_eq!(openings_of(&made.world.env, "v1"), ["a live object"]);
    run.signals.send(Signal::Interrupt);
    let (_, err) = over(run, 0).await;
    assert!(closing(&err, "session", "Ctrl-C"), "{err}");
    let shown = |row: &String| {
        ["UP", "SKIPPED", "WARN"]
            .iter()
            .any(|status| row.starts_with(&format!("gate {status} v1")))
    };
    assert!(!rows(&err).iter().any(shown), "{err}");
    assert!(made.control.opened().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_while_the_keychain_program_runs_to_make_the_store_makes_no_store() {
    let mut made = made(&[]);
    made.inventory(json!({"gate": [gate_target("c1", Some(CF))]}));
    // The program that keeps the key of the store takes a moment, and says when it begins.
    let begun = made.world.folder.at("storing");
    for name in ["KSPROXY_SECRET_TOOL", "KSPROXY_SECURITY"] {
        let inner = made.world.env[name].clone();
        let script =
            format!("#!/bin/sh\ncase \"$1\" in store|-i) : > '{begun}'; sleep 1 ;; esac\nexec '{inner}' \"$@\"\n");
        let program = made.world.folder.script(&format!("slow-{name}"), &script);
        made.world.env.insert(name.into(), program);
    }
    made.world.env.insert("DBUS_SESSION_BUS_ADDRESS".into(), BUS.into());
    let typed = typing(&[Types("good-typed")]);
    let run = made.run(all(), Some(&typed));
    until("the keychain program to keep the key", || {
        std::fs::metadata(&begun).is_ok()
    })
    .await;
    run.signals.send(Signal::Interrupt);
    let (_, err) = over(run, 0).await;
    assert!(gate_row(&err, "UP", "c1", "1 rule"), "{err}");
    assert!(closing(&err, "session", "Ctrl-C"), "{err}");
    assert!(!err.contains("remembered"), "{err}");
    assert!(
        std::fs::metadata(format!("{}/key.json", made.vault())).is_err(),
        "no store is made"
    );
    assert_eq!(made.stored(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_that_ends_on_its_own_stops_the_others_before_anything_more_of_them_opens() {
    let mut made = made(&[("SHOP_VAR_TOKEN", "good-var")]);
    made.world.env.insert("JIRA_VAR_TOKEN".into(), "bad-jira".into());
    made.project(
        "shop",
        json!({"gate": [gate_target("s1", Some(CF)), gate_target("s2", Some("SHOP_VAR_TOKEN"))]}),
    );
    made.project("jira", json!({"gate": [gate_target("slowj", Some("JIRA_VAR_TOKEN"))]}));
    // shop waits at its question; then jira's only target is refused, and jira ends on its own.
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let tty = Tty::new(true);
    let (keeps, control) = (asked.clone(), made.control.clone());
    *lock(&tty.on_write) = Some(Box::new(move |text: &str| {
        if !text.ends_with("(hidden, Enter to skip): ") {
            return;
        }
        lock(&keeps).push(text.to_owned());
        let control = control.clone();
        std::thread::spawn(move || {
            while *lock(&control.slow_waits) == 0 {
                std::thread::sleep(Duration::from_millis(5));
            }
            control.release_slow();
        });
    }));
    let kinds = made.kinds.clone();
    let used = tty.clone();
    let run = launch_many(
        &made.world.env,
        &[Some("shop"), Some("jira")],
        false,
        all(),
        plain(),
        move |host: &mut Host, _| {
            host.kinds = kinds;
            host.terminal = Some(used.terminal(host.io.stderr.clone(), host.signals.clone()));
        },
    );
    let (_, err) = many_over(run, 1).await;
    assert_eq!(*lock(&asked), [question(CF, "s1", "[shop] ")]);
    for row in ["gate UP shop/s1", "gate SKIPPED shop/s1"] {
        assert!(!rows(&err).iter().any(|line| line.starts_with(row)), "{err}");
    }
    assert!(!err.contains("shop/s2"), "{err}");
    assert!(!err.contains("[shop] nothing could be opened"), "{err}");
    assert!(closing(&err, "shop", "another project stopped"), "{err}");
    assert_eq!(made.control.opened(), ["slowj"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shared_store_gets_none_of_the_credential_variables_of_a_project_that_is_not_run() {
    let mut made = made(&[(JIRA, "good-jira"), ("OPS_TOKEN", "good-ops")]);
    made.world.env.insert("DBUS_SESSION_BUS_ADDRESS".into(), BUS.into());
    made.project("shop", json!({"gate": [gate_target("s1", Some(CF))]}));
    made.project("jira", json!({"gate": [gate_target("j1", Some(JIRA))]}));
    made.project("ops", json!({"gate": [gate_target("o1", Some("OPS_TOKEN"))]}));
    made.remember(&[(CF, "good-stored")], true).await;
    // Each call of a keychain program adds the variables it got.
    let log = made.world.folder.at("keychain-env");
    for name in ["KSPROXY_SECRET_TOOL", "KSPROXY_SECURITY"] {
        let inner = made.world.env[name].clone();
        let script = format!("#!/bin/sh\nenv >> '{log}'\nexec '{inner}' \"$@\"\n");
        let program = made.world.folder.script(&format!("told-{name}"), &script);
        made.world.env.insert(name.into(), program);
    }
    let run = made.many(&[Some("shop"), Some("jira")], false, None);
    many_ready_then_stop(run, &["shop", "jira"]).await;
    assert_eq!(made.control.sorted(), ["j1", "s1"]);
    let names = names_in(&log);
    assert!(
        names.contains(&"FAKE_KEYCHAIN".to_owned()),
        "the store reached the keychain"
    );
    for name in [JIRA, "OPS_TOKEN"] {
        assert!(!names.contains(&name.to_owned()), "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_gives_its_command_no_variable_of_the_default_inventory_when_the_projects_folder_cannot_be_listed() {
    // As root a folder can be listed whatever its mode.
    // SAFETY: geteuid only reads.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let mut made = made(&[("DEF_TOKEN", "good-def"), ("FAKE_SECRET_OUT", "good-shop")]);
    let env_file = made.with_env_file();
    made.inventory(json!({"gate": [gate_target("d1", Some("DEF_TOKEN"))]}));
    made.project(
        "shop",
        json!({"gate": [gate_target("s1", Some(CF))], "secrets": {(CF): {}}}),
    );
    let projects = made.world.folder.at("c/projects");
    // The folder can be entered, so the file of shop is read, but not listed.
    std::fs::set_permissions(&projects, std::fs::Permissions::from_mode(0o100)).expect("set");
    let env = paths::with_project(&made.world.env, Some("shop"));
    let kinds = made.kinds.clone();
    let run = session::run(&env, all(), move |host| host.kinds = kinds);
    run.ready().await;
    let (code, _, err) = run.stop().await;
    std::fs::set_permissions(&projects, std::fs::Permissions::from_mode(0o700)).expect("set");
    assert_eq!(code, Ok(0), "{err}");
    let names = names_in(&env_file);
    assert!(names.contains(&"FAKE_SECRET_OUT".to_owned()), "{names:?}");
    assert!(
        !names.contains(&"DEF_TOKEN".to_owned()),
        "the credential of the default inventory"
    );
}

#[cfg(target_os = "linux")]
mod passphrase {
    use ksp_start::targets::Named;

    use super::Answer::CtrlC;
    use ksp_secrets::vault_access::{ASK_AGAIN, ASK_NEW_PASSPHRASE, ASK_PASSPHRASE, LOCKED, LOCKED_NO_TERMINAL};

    use super::*;

    const GOOD: &str = "good-value";

    #[tokio::test(flavor = "multi_thread")]
    async fn a_typed_value_is_remembered_only_after_its_target_opened() {
        let mut made = made(&[]);
        made.world.env.insert("DBUS_SESSION_BUS_ADDRESS".into(), BUS.into());
        made.inventory(json!({"gate": [gate_target("c1", Some(CF))]}));
        // A typing mistake: the target is skipped, nothing is remembered, and no store is made.
        let first = typing(&[Types("bad-value")]);
        let (_, err) = over(made.run(all(), Some(&first)), 1).await;
        assert_eq!(first.asked(), [question(CF, "c1", "")]);
        assert!(gate_row(&err, "SKIPPED", "c1", "the token was refused"), "{err}");
        assert!(!err.contains("remembered"), "{err}");
        assert_eq!(made.stored(), 0);
        assert_eq!(first.raws(), 1);
        assert!(first.raw_off());

        // The next start asks again; the right value opens the target, and then it is remembered.
        let second = typing(&[Types(GOOD)]);
        let (_, err) = ready_then_stop(made.run(all(), Some(&second))).await;
        assert_eq!(second.asked(), [question(CF, "c1", "")]);
        let up = err.find("UP       c1").expect("the UP row");
        assert!(
            err.find("remembered CLOUDFLARE_API_TOKEN\n").is_some_and(|at| at > up),
            "{err}"
        );

        // A third start asks nothing and opens with the remembered value.
        let third = typing(&[]);
        let (_, err) = ready_then_stop(made.run(all(), Some(&third))).await;
        assert!(third.events().is_empty());
        assert!(gate_row(&err, "UP", "c1", "1 rule"), "{err}");
        assert!(!err.contains("remembered"), "{err}");
        assert_eq!(made.control.opened(), ["c1", "c1", "c1"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_warn_in_place_of_up_still_remembers_and_a_target_not_selected_is_never_asked_for() {
        let made = made(&[]);
        made.inventory(json!({"gate": [gate_target("warn1", Some(CF)), gate_target("other", Some(JIRA))]}));
        let typed = typing(&[Types(GOOD), Types(PASS), Types(PASS)]);
        let options = StartOptions {
            named: Named {
                kinds: [("gate".to_owned(), vec!["warn1".to_owned()])].into(),
                ports: None,
            },
            ..StartOptions::default()
        };
        let (_, err) = ready_then_stop(made.run(options, Some(&typed))).await;
        assert_eq!(
            typed.asked(),
            [
                question(CF, "warn1", ""),
                ASK_NEW_PASSPHRASE.to_owned(),
                ASK_AGAIN.to_owned()
            ]
        );
        // The store is made after the WARN, with the new passphrase typed twice, then the value is remembered.
        let warned = err.find("the service answered slowly").expect("the WARN row");
        let new = err.find(ASK_NEW_PASSPHRASE).expect("the new passphrase");
        let kept = err.find("remembered CLOUDFLARE_API_TOKEN\n").expect("remembered");
        assert!(warned < new && new < kept, "{err}");
        assert_eq!(made.stored(), 1);
        assert_eq!(made.control.opened(), ["warn1"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_locked_store_skips_only_the_targets_that_need_it() {
        let made = made(&[(JIRA, "good-jira"), ("FAKE_SECRET_OUT", "good-cmd")]);
        made.inventory(
            json!({"gate": [gate_target("s1", Some(CF)), gate_target("v1", Some(JIRA)),
            gate_target("k1", Some("SHOP_TOKEN"))], "secrets": {"SHOP_TOKEN": {}}}),
        );
        made.remember(&[(CF, "good-stored")], false).await;
        // Three wrong passphrases.
        let typed = typing(&[Types("wrong-1"), Types("wrong-2"), Types("wrong-3")]);
        let (_, err) = ready_then_stop(made.run(all(), Some(&typed))).await;
        assert_eq!(typed.asked(), [ASK_PASSPHRASE; 3]);
        assert!(gate_row(&err, "SKIPPED", "s1", LOCKED), "{err}");
        assert!(
            gate_row(&err, "UP", "v1", "1 rule") && gate_row(&err, "UP", "k1", "1 rule"),
            "{err}"
        );
        assert_eq!(made.control.opened(), ["v1", "k1"]);
        // No terminal: nothing is written as a question.
        let (_, err) = ready_then_stop(made.run(all(), None)).await;
        assert!(gate_row(&err, "SKIPPED", "s1", LOCKED_NO_TERMINAL), "{err}");
        assert!(!err.contains("hidden"), "{err}");
        assert!(
            gate_row(&err, "UP", "v1", "1 rule") && gate_row(&err, "UP", "k1", "1 rule"),
            "{err}"
        );
    }

    fn files_under(folder: &str) -> Vec<std::path::PathBuf> {
        let mut folders = vec![std::path::PathBuf::from(folder)];
        let mut files = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let kind = entry.file_type().expect("a type");
                if kind.is_dir() {
                    folders.push(entry.path());
                } else if kind.is_file() {
                    files.push(entry.path());
                }
            }
        }
        files
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn no_value_is_in_an_output_the_log_or_the_session() {
        let values = ["good-typed-1111", "good-cmd-2222", "good-stored-3333"];
        let made = made(&[("FAKE_SECRET_OUT", values[1])]);
        made.inventory(
            json!({"gate": [gate_target("t1", Some("TYPED_TOKEN")), gate_target("t2", Some("CMD_TOKEN")),
            gate_target("t3", Some("STORED_TOKEN"))], "secrets": {"CMD_TOKEN": {}}}),
        );
        made.remember(&[("STORED_TOKEN", values[2])], false).await;
        let typed = typing(&[Types(PASS), Types("good-typed-1111")]);
        let run = made.run(all(), Some(&typed));
        run.ready().await;
        // Every file of the state folder while the session runs: session.json, AGENT.md, the audit log and the store.
        let check = |texts: [String; 2]| {
            let files = files_under(&made.world.folder.at("s"));
            for value in values {
                assert!(texts.iter().all(|text| !text.contains(value)), "a value in the output");
                for file in &files {
                    let held = std::fs::read(file).unwrap_or_default();
                    let found = held.windows(value.len()).any(|part| part == value.as_bytes());
                    assert!(!found, "a value in {file:?}");
                }
            }
            files
        };
        let files = check([run.out.text(), run.err.text()]);
        for name in ["session.json", "AGENT.md", "audit.log"] {
            assert!(files.iter().any(|file| file.ends_with(name)), "{name}");
        }
        assert_eq!(made.stored(), 2);
        let (code, out, err) = run.stop().await;
        assert_eq!(code, Ok(0));
        check([out, err.clone()]);
        assert!(err.contains("remembered TYPED_TOKEN\n"), "{err}");
        for name in ["t1", "t2", "t3"] {
            assert!(gate_row(&err, "UP", name, "1 rule"), "{err}");
        }
        let log = std::fs::read_to_string(made.world.state("logs/audit.log")).expect("the log");
        assert!(!log.contains("remembered"), "remembered is never in the audit log");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_start_of_several_projects_asks_the_passphrase_once() {
        let made = made(&[]);
        made.project("shop", json!({"gate": [gate_target("s1", Some(CF))]}));
        made.project("jira", json!({"gate": [gate_target("j1", Some(JIRA))]}));
        made.remember(&[(CF, "good-shop"), (JIRA, "good-jira")], false).await;
        let typed = typing(&[Types(PASS)]);
        let run = made.many(&[Some("shop"), Some("jira")], false, Some(&typed));
        many_ready_then_stop(run, &["shop", "jira"]).await;
        assert_eq!(typed.asked(), [ASK_PASSPHRASE]);
        assert_eq!(made.control.sorted(), ["j1", "s1"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn all_projects_ask_the_passphrase_once_also_when_one_of_them_is_left_out() {
        let made = made(&[]);
        made.project("shop", json!({"gate": [gate_target("s1", Some(CF))]}));
        made.project("jira", json!({"gate": [gate_target("j1", Some(JIRA))]}));
        made.project("ops", json!({"gate": [gate_target("o1", Some("OPS_TOKEN"))]}));
        // The remembered value of ops is one that the service refuses.
        made.remember(
            &[(CF, "good-shop"), (JIRA, "good-jira"), ("OPS_TOKEN", "bad-ops")],
            false,
        )
        .await;
        let typed = typing(&[Types(PASS)]);
        let names = [None, Some("jira"), Some("ops"), Some("shop")];
        let run = made.many(&names, true, Some(&typed));
        run.shows("mcp-template claude --all-projects").await;
        let err = run.err.text();
        assert!(err.starts_with("[default] nothing to open: left out\n"), "{err}");
        let could = err.find("[ops] nothing could be opened\n").expect("ops");
        assert!(err[could..].contains("[ops] nothing to open: left out\n"), "{err}");
        run.shows("[shop] Leave this running").await;
        run.shows("[jira] Leave this running").await;
        assert!(!run.err.text().contains("CLOSING"));
        assert_eq!(run.stop().await.0, Ok(0));
        assert_eq!(typed.asked(), [ASK_PASSPHRASE]);
        assert_eq!(made.control.sorted(), ["j1", "o1", "s1"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn all_projects_ctrl_c_at_the_question_of_one_project_ends_every_project_and_none_is_left_out() {
        let made = made(&[]);
        made.project("shop", json!({"gate": [gate_target("s1", None)]}));
        made.project("ops", json!({"gate": [gate_target("o1", Some(CF))]}));
        made.remember(&[(CF, "good-ops")], false).await;
        let typed = typing(&[CtrlC]);
        let run = made.many(&[None, Some("ops"), Some("shop")], true, Some(&typed));
        let (out, err) = many_over(run, 0).await;
        assert_eq!(typed.asked(), [ASK_PASSPHRASE]);
        for name in ["shop", "ops"] {
            assert!(closing(&err, name, "Ctrl-C"), "{err}");
        }
        let left: Vec<&str> = err.lines().filter(|line| line.ends_with("left out")).collect();
        assert_eq!(left, ["[default] nothing to open: left out"]);
        assert!(!out.contains("one entry for every project"), "{out}");
    }

    // A project that is left out ends by itself, with no stop asked: the shared terminal goes on asking.
    async fn a_question_of_shop(ops_target: &str, shop: Value) {
        let mut made = made(&[("OPS_TOKEN", "refused-ops")]);
        made.world.env.insert("DBUS_SESSION_BUS_ADDRESS".into(), BUS.into());
        made.project("shop", json!({"gate": shop}));
        made.project("ops", json!({"gate": [gate_target(ops_target, Some("OPS_TOKEN"))]}));
        let tty = Tty::new(true);
        let used = tty.clone();
        let kinds = made.kinds.clone();
        let run = launch_many(
            &made.world.env,
            &[None, Some("ops"), Some("shop")],
            true,
            all(),
            plain(),
            move |host: &mut Host, _| {
                host.kinds = kinds;
                host.terminal = Some(used.terminal(host.io.stderr.clone(), host.signals.clone()));
            },
        );
        let left_out = |text: &str| text.contains("[ops] nothing to open: left out\n");
        let asked = question(CF, "s1", "[shop] ");
        let waits = || *lock(&made.control.slow_waits) == 1;
        if ops_target == "slow2" {
            run.until("the question of shop", |run| run.err.text().contains(&asked))
                .await;
            until("ops to wait in its open", waits).await;
            assert!(
                !left_out(&run.err.text()),
                "ops is still opening when the question is asked"
            );
            made.control.release_slow();
            run.until("ops to be left out", |run| left_out(&run.err.text())).await;
        } else {
            run.until("ops to be left out while shop opens", |run| {
                left_out(&run.err.text()) && waits()
            })
            .await;
            assert!(!run.err.text().contains(&asked), "nothing was asked yet");
            made.control.release_slow();
            run.until("the question of shop", |run| run.err.text().contains(&asked))
                .await;
        }
        tty.types("good-shop\r");
        run.shows("[shop] Leave this running").await;
        let err = run.err.text();
        assert!(gate_row(&err, "UP", "shop/s1", "1 rule"), "{err}");
        assert!(!err.contains("CLOSING"), "{err}");
        assert_eq!(run.stop().await.0, Ok(0));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_question_of_shop_that_is_open_while_ops_is_left_out_is_answered() {
        a_question_of_shop("slow2", json!([gate_target("s1", Some(CF))])).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_question_of_shop_that_is_asked_after_ops_was_left_out_is_answered() {
        a_question_of_shop("o1", json!([gate_target("slow1", None), gate_target("s1", Some(CF))])).await;
    }

    // A stop while slow1 opens, after its value was typed: the target still opens, but nothing more is asked, no
    // keychain program runs, and nothing is remembered or stored.
    async fn a_stop_while_a_target_opens(how: &str) {
        let unlocked = how == "a store already unlocked";
        let mut made = made(&[]);
        let mut targets = vec![gate_target("slow1", Some(CF))];
        if unlocked {
            targets.insert(0, gate_target("s1", Some("OTHER_TOKEN")));
        }
        made.inventory(json!({"gate": targets}));
        if how != "no store" {
            made.remember(&[("OTHER_TOKEN", "good-other")], how == "a keychain store")
                .await;
        }
        if how == "a keychain store" {
            made.world.env.insert("DBUS_SESSION_BUS_ADDRESS".into(), BUS.into());
        }
        let answers: &[Answer] = if unlocked {
            &[Types(PASS), Types("good-typed")]
        } else {
            &[Types("good-typed")]
        };
        let typed = typing(answers);
        let run = made.run(all(), Some(&typed));
        until("slow1 to open", || *lock(&made.control.slow_waits) == 1).await;
        let (calls, items) = (made.keychain_calls(), made.stored());
        run.signals.send(Signal::Interrupt);
        // Nothing shows that the stop was taken while the open still runs; the case fails, and does not pass, when it
        // was not.
        tokio::time::sleep(Duration::from_millis(300)).await;
        made.control.release_slow();
        let (_, err) = over(run, 0).await;
        let mut want = Vec::new();
        if unlocked {
            want.push(ASK_PASSPHRASE.to_owned());
        }
        want.push(question(CF, "slow1", ""));
        assert_eq!(typed.asked(), want);
        assert!(has_row(&err, "gate slow1 UP 1 rule"), "{err}");
        assert!(closing(&err, "session", "Ctrl-C"), "{err}");
        assert!(!err.contains("remembered"), "{err}");
        assert_eq!(made.keychain_calls(), calls, "no keychain program after the stop");
        assert_eq!(made.stored(), items);
        if how == "no store" {
            assert!(std::fs::metadata(made.vault()).is_err(), "no store is made");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_stop_while_a_target_opens_remembers_nothing_with_no_store() {
        a_stop_while_a_target_opens("no store").await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_stop_while_a_target_opens_remembers_nothing_with_a_keychain_store() {
        a_stop_while_a_target_opens("a keychain store").await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_stop_while_a_target_opens_remembers_nothing_with_a_store_already_unlocked() {
        a_stop_while_a_target_opens("a store already unlocked").await;
    }

    // One thread, so that the projects take the terminal in their order, as in Node.
    #[tokio::test(flavor = "current_thread")]
    async fn after_ctrl_c_the_project_that_waited_for_the_terminal_asks_nothing_and_opens_nothing() {
        let mut made = made(&[("FAKE_SECRET_SLEEP", "60")]);
        made.with_pid_file();
        made.project(
            "shop",
            json!({"gate": [gate_target("s1", Some(CF))], "secrets": {(CF): {}}}),
        );
        made.project("jira", json!({"gate": [gate_target("j1", Some(JIRA))]}));
        made.remember(&[(JIRA, "good-jira")], false).await;
        let typed = typing(&[]);
        let run = made.many(&[Some("shop"), Some("jira")], false, Some(&typed));
        until("the command of shop to run", || made.command_pid().is_some()).await;
        run.signals.send(Signal::Interrupt);
        let (_, err) = many_over(run, 0).await;
        assert!(typed.events().is_empty(), "no passphrase is asked after Ctrl-C");
        assert!(!said_up_or_skipped(&err), "{err}");
        for name in ["shop", "jira"] {
            assert!(closing(&err, name, "Ctrl-C"), "{err}");
        }
        assert!(made.control.opened().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_stop_while_the_passphrase_is_asked_ends_the_question_and_nothing_more_opens() {
        let made = made(&[(JIRA, "good-jira")]);
        made.inventory(json!({"gate": [gate_target("s1", Some(CF)), gate_target("v1", Some(JIRA))]}));
        made.remember(&[(CF, "good-stored")], false).await;
        let typed = typing(&[Sends(Signal::Interrupt)]);
        let (_, err) = over(made.run(all(), Some(&typed)), 0).await;
        assert_eq!(typed.asked(), [ASK_PASSPHRASE]);
        // The stop gave the store its answer: no SKIPPED line repeats it as if it were the reason.
        assert!(!err.contains("SKIPPED"), "{err}");
        assert!(closing(&err, "session", "Ctrl-C"), "{err}");
        assert!(typed.raw_off());
        assert!(made.control.opened().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_stop_while_the_store_is_made_for_a_reviewer_key_makes_no_store_and_remembers_nothing() {
        let mut made = review_made(json!({}), &[]);
        made.world.env.remove("DBUS_SESSION_BUS_ADDRESS");
        let typed = typing(&[Types("jira-typed-key"), Sends(Signal::Interrupt)]);
        let (_, err) = over(made.run(all(), Some(&typed)), 0).await;
        assert_eq!(
            typed.asked(),
            [question(JIRA, "the reviewer r1", ""), ASK_NEW_PASSPHRASE.to_owned()]
        );
        assert!(closing(&err, "session", "Ctrl-C"), "{err}");
        assert!(!err.contains("remembered"), "{err}");
        assert!(
            std::fs::metadata(format!("{}/key.json", made.vault())).is_err(),
            "no store is made"
        );
        assert!(std::fs::metadata(made.review_socket()).is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn ctrl_c_typed_at_a_question_opens_nothing_more_in_any_project() {
        let made = made(&[("SHOP_VAR_TOKEN", "good-var")]);
        made.project(
            "shop",
            json!({"gate": [gate_target("s1", Some(CF)), gate_target("s2", Some("SHOP_VAR_TOKEN"))]}),
        );
        made.project("jira", json!({"gate": [gate_target("j1", Some(JIRA))]}));
        made.remember(&[(JIRA, "good-jira")], false).await;
        let kinds = made.kinds.clone();
        let run = term::launch_many_typed(
            &made.world.env,
            &[Some("shop"), Some("jira")],
            all(),
            plain(),
            move |host: &mut Host, _| host.kinds = kinds,
        );
        run.until("the question", |run| run.err.text().contains("(hidden"))
            .await;
        run.types("\u{3}");
        let (_, err) = many_over(run, 0).await;
        assert_eq!(
            err.matches("(hidden").count(),
            1,
            "one question, then nothing is asked: {err}"
        );
        assert!(!said_up_or_skipped(&err) && !err.contains("shop/s2"), "{err}");
        for name in ["shop", "jira"] {
            assert!(closing(&err, name, "Ctrl-C"), "{err}");
        }
        assert!(made.control.opened().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_project_that_begins_to_end_on_its_own_stops_the_others_before_its_clean_up_ends() {
        // As root a folder cannot be made unwritable.
        // SAFETY: geteuid only reads.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let made = made(&[("JIRA_VAR_TOKEN", "good-j"), ("SHOP_VAR_TOKEN", "good-var")]);
        made.project(
            "shop",
            json!({"gate": [gate_target("s1", Some(CF)), gate_target("s2", Some("SHOP_VAR_TOKEN"))]}),
        );
        made.project(
            "jira",
            json!({"lag": [{"name": "j1", "tokenEnv": "JIRA_VAR_TOKEN", "allow": ["ping"]}]}),
        );
        let session = paths::session_dir(&paths::with_project(&made.world.env, Some("jira"))).expect("a folder");
        // jira begins once shop asks: what ends on its own here does so while a question is open. Node has this order
        // from its event loop.
        made.control.lag_begins.send_replace(false);
        let begins = made.control.lag_begins.clone();
        let tty = Tty::new(true);
        let prompts = Arc::new(Mutex::new(Vec::<String>::new()));
        let keeps = prompts.clone();
        *lock(&tty.on_write) = Some(Box::new(move |text: &str| {
            if is_question(text) {
                lock(&keeps).push(text.to_owned());
                begins.send_replace(true);
            }
        }));
        let used = tty.clone();
        let kinds = made.kinds.clone();
        let folder = session.clone();
        let run = launch_many(
            &made.world.env,
            &[Some("shop"), Some("jira")],
            false,
            all(),
            plain(),
            move |host: &mut Host, _| {
                host.kinds = kinds;
                host.terminal = Some(used.terminal(host.io.stderr.clone(), host.signals.clone()));
            },
        );
        // jira can write no more once its target is up.
        run.err.on_write(Box::new(move |text, _| {
            if has_row(text, "lag UP jira/j1 1 rule") {
                std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o500))?;
            }
            Ok(())
        }));
        run.until("the question of shop and the CLOSING of jira", |run| {
            !lock(&prompts).is_empty()
                && rows(&run.err.text())
                    .iter()
                    // The row follows the prompt on its line.
                    .any(|row| row.contains("-- jira CLOSING "))
        })
        .await;
        // shop's question is answered only once jira began to end; its close then waits for shop to close.
        tty.types("good-typed\r");
        run.until("the CLOSING of shop", |run| {
            closing(&run.err.text(), "shop", "another project stopped")
        })
        .await;
        made.control.lag.send_modify(|n| *n += 1);
        let (code, _, err) = run.ended().await;
        std::fs::set_permissions(&session, std::fs::Permissions::from_mode(0o700)).expect("set");
        assert_eq!(code, Ok(1), "{err}");
        assert!(
            rows(&err).iter().any(|row| row.contains("-- jira CLOSING error: ")),
            "{err}"
        );
        assert_eq!(
            *lock(&prompts),
            [question(CF, "s1", "[shop] ")],
            "nothing is asked after the question"
        );
        assert!(
            !rows(&err)
                .iter()
                .any(|row| row.contains("shop/s1") || row.contains("shop/s2")),
            "{err}"
        );
        assert!(!err.contains("remembered"), "{err}");
        assert!(
            std::fs::metadata(format!("{}/key.json", made.vault())).is_err(),
            "no store is made"
        );
        assert!(made.control.opened().is_empty());
    }
}
