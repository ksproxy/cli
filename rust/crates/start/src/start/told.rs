//! test/start-web-secrets.test.js: what `start` tells the web page of its secrets. The names, sources and dates of a
//! project's secrets, again after each reconnect, and the names of the store once. The page is a stand-in that keeps
//! every line it is given: no value, file path or user name may be in them, and the page never causes a question.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_base::checks::Checked;
use ksp_base::opening_line::Exclusive;
use ksp_base::stand_ins::EchoKind;
use ksp_base::traits::{
    Boxed, CheckCtx, Checkup, Decided, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, OwnerTerminal, RecordCtx,
    Secrets, Stop, Tool, Turn, Typed, ValidateCtx,
};
use ksp_base::{Env, Object, js};
use ksp_secrets::vault_access::VaultAccess;
use serde_json::{Value, json};

use super::output::lock;
use super::state::Run;
use super::{Host, StartOptions, start};
use crate::io::{Io, Stream};
use crate::signals::{ProcessSignals, Signal};

/// Every value, path and user name below holds it; no name of a variable does.
const MARK: &str = "ZXQ";

// The echo kind with the secrets of a target: a variable for a token, one that holds a user name, and a key file.
struct Gate;

impl Gate {
    const OWN: [&'static str; 5] = ["tokenEnv", "userEnv", "keyFile", "needs", "review"];
}

impl Kind for Gate {
    fn names(&self) -> &'static Names {
        EchoKind.names()
    }
    fn tool(&self) -> &'static Tool {
        EchoKind.tool()
    }
    fn definition(&self) -> Value {
        EchoKind.definition()
    }
    fn tool_bullet(&self) -> &'static str {
        EchoKind.tool_bullet()
    }
    fn sample(&self) -> Vec<Object> {
        EchoKind.sample()
    }
    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        let mut plain = entry.clone();
        for field in Gate::OWN {
            plain.shift_remove(field);
        }
        let mut target = EchoKind.validate(&plain, place, ctx)?;
        for field in Gate::OWN {
            if let Some(value) = entry.get(field) {
                target.insert(field.into(), value.clone());
            }
        }
        Ok(target)
    }
    fn brokered(&self) -> bool {
        true
    }
    fn secrets(&self, target: &Object) -> Secrets {
        let field = |name: &str| target.get(name).and_then(Value::as_str).map(str::to_owned);
        let users: Vec<String> = field("userEnv").into_iter().collect();
        Secrets {
            env: field("tokenEnv").into_iter().chain(users.clone()).collect(),
            files: field("keyFile").into_iter().collect(),
            users,
            ..Secrets::default()
        }
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        "echo".to_owned()
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        let token = target.get("tokenEnv").and_then(Value::as_str);
        let needed = target.get("needs").is_some();
        let missing = needed && token.is_some_and(|name| !ctx.secrets.contains_key(name));
        Box::pin(async move {
            if missing {
                return Err(OpenFailed::from("no token".to_owned()));
            }
            Ok(Opened {
                target: target.clone(),
                ..Opened::default()
            })
        })
    }
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        EchoKind.record(opened, ctx)
    }
    fn down_message(&self, session_target: &Object, state: &str, opened: &Opened) -> String {
        EchoKind.down_message(session_target, state, opened)
    }
    fn back_message(&self) -> &'static str {
        EchoKind.back_message()
    }
    fn probe<'a>(&'a self, _: &'a Object, _: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        Box::pin(async { Some("up".to_owned()) })
    }
    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        EchoKind.doctor(ctx)
    }
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        EchoKind.decide(target, input, env)
    }
    fn agent_section(&self, session_target: &Object) -> String {
        EchoKind.agent_section(session_target)
    }
}

/// A terminal that keeps the questions; `answers` are typed for the names that they hold.
#[derive(Default)]
struct Asked {
    answers: Vec<(&'static str, String)>,
    asked: Mutex<VecDeque<String>>,
    stopped: AtomicBool,
}

struct AskedTurn<'a>(&'a Asked);

impl Turn for AskedTurn<'_> {
    fn ask<'a>(&'a mut self, prompt: &'a str, _: Option<Stop>) -> Boxed<'a, Typed> {
        Box::pin(async move {
            lock(&self.0.asked).push_back(prompt.to_owned());
            let answer = self
                .0
                .answers
                .iter()
                .find(|(name, _)| prompt.contains(&format!("{name} for ")));
            Typed::Text(answer.map(|(_, value)| value.clone()).unwrap_or_default())
        })
    }
    fn note(&mut self, _: &str) {}
    fn ended(&self) -> bool {
        false
    }
}

impl Exclusive for Asked {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        Box::pin(async move { work(false) })
    }
}

impl OwnerTerminal for Asked {
    fn can_ask(&self) -> bool {
        true
    }
    fn exclusive(&self, _: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        Box::pin(async move { Box::new(AskedTurn(self)) as Box<dyn Turn> })
    }
    fn note(&self, _: &str) {}
    fn ctrl_c_cancels<'a>(
        &'a self,
        _: Option<Stop>,
        _: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        work
    }
    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct Kept(Mutex<String>);

impl Stream for Kept {
    fn write(&self, text: &str) -> std::io::Result<()> {
        lock(&self.0).push_str(text);
        Ok(())
    }
    fn is_tty(&self) -> bool {
        false
    }
    fn columns(&self) -> Option<u64> {
        None
    }
    fn rows(&self) -> Option<u64> {
        None
    }
    fn device(&self) -> Option<u64> {
        None
    }
}

type Sent = Arc<Mutex<Vec<Value>>>;

struct World {
    folder: PathBuf,
    env: Env,
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).ok();
    }
}

impl World {
    fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.folder.display())
    }

    /// Targets, the names that a command gives, and variables.
    fn new(test: &str, targets: &[Value], commands: &[&str], variables: &[(&str, &str)]) -> World {
        let folder = PathBuf::from(format!("/tmp/ksl-{}-{test}", tmp_names::tag()));
        std::fs::remove_dir_all(&folder).ok();
        std::fs::create_dir_all(folder.join("c")).expect("a folder");
        let folder = folder.canonicalize().expect("its real path");
        let mut world = World {
            folder,
            env: Env::new(),
        };
        let path = std::env::var("PATH").expect("a PATH");
        let node = path
            .split(':')
            .map(|dir| format!("{dir}/node"))
            .find(|file| std::path::Path::new(file).exists())
            .expect("node");
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../test/fixtures");
        let command = json!({ "command": [node, format!("{fixtures}/fake-secret-cmd.js")] });
        let secrets: Object = commands
            .iter()
            .map(|name| ((*name).to_owned(), command.clone()))
            .collect();
        let inventory = json!({
            "reviewers": { "r1": { "baseUrl": "http://127.0.0.1:9", "model": "made-up", "keyEnv": "REV_KEY" } },
            "secrets": secrets,
            "targets": { "echo": targets },
        });
        std::fs::write(world.at("c/inventory.json"), js::stringify(&inventory)).expect("written");
        let own = [
            ("PATH", path),
            ("HOME", world.at("")),
            ("KSPROXY_CONFIG_DIR", world.at("c")),
            ("KSPROXY_STATE_DIR", world.at("s")),
            ("KSPROXY_HEALTH_MS", "600000".to_owned()),
            ("KSPROXY_SECRET_TOOL", format!("{fixtures}/fake-secret-tool.js")),
            ("KSPROXY_SECURITY", format!("{fixtures}/fake-security.js")),
            ("FAKE_KEYCHAIN_FILE", world.at("keychain-items.json")),
        ];
        world.env = own
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .chain(
                variables
                    .iter()
                    .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
            )
            .collect();
        world
    }

    fn keychain(&mut self) {
        self.env
            .insert("DBUS_SESSION_BUS_ADDRESS".into(), "unix:path=/run/user/1000/bus".into());
    }

    /// Writes a value into the store, as `ksproxy secrets set` does.
    async fn remember(&self, name: &str, value: &str) {
        let terminal = Arc::new(Asked {
            answers: Vec::new(),
            ..Asked::default()
        });
        let store = VaultAccess::new(self.env.clone(), terminal).expect("a store");
        store.write("secret", name, &json!(value)).await.expect("written");
    }
}

struct Session {
    sent: Sent,
    terminal: Arc<Asked>,
    out: Arc<Kept>,
    signals: ProcessSignals,
    socket: String,
    running: tokio::task::JoinHandle<Result<i32, String>>,
    _input: std::fs::File,
}

async fn until(what: &str, done: impl Fn() -> bool) {
    let started = std::time::Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(60), "waited for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

impl Session {
    fn begin(world: &World, answers: Vec<(&'static str, String)>) -> Session {
        let out = Arc::new(Kept::default());
        let mut io = Io::own();
        io.stdout = out.clone();
        io.stderr = Arc::new(Kept::default());
        let signals = ProcessSignals::listen().expect("listen");
        let input = std::fs::File::open("/dev/null").expect("no input");
        let input_fd = std::os::fd::AsRawFd::as_raw_fd(&input);
        let kinds = Arc::new(Kinds(vec![Arc::new(Gate)]));
        let mut host = Host::new(kinds, io, crate::input::Input::from_fd(input_fd), signals.clone());
        let terminal = Arc::new(Asked {
            answers,
            ..Asked::default()
        });
        host.terminal = Some(terminal.clone());
        host.hooks.fail_calls = Some("no call socket".to_owned());
        let sent = Sent::default();
        let page = sent.clone();
        host.hooks.made = Some(Arc::new(move |run: &Arc<Run>| {
            let page = page.clone();
            let _ = run
                .page
                .set(Arc::new(move |line: &Value| lock(&page).push(line.clone())));
        }));
        let options = StartOptions {
            all: true,
            ..StartOptions::default()
        };
        let running = tokio::spawn(start(options, world.env.clone(), host));
        Session {
            sent,
            terminal,
            out,
            signals,
            socket: world.at("s/s/ctl-sock"),
            running,
            _input: input,
        }
    }

    async fn ready(&self) {
        until("the session", || lock(&self.out.0).contains("Leave this running")).await;
        until("the control socket", || std::path::Path::new(&self.socket).exists()).await;
    }

    async fn reconnect(&self, name: &str) {
        let ended = ksp_wire::control::ask_control(&self.socket, name, |_| true).await;
        assert!(matches!(ended, ksp_wire::control::Asked::End(true)), "{name}");
    }

    fn lines(&self, name: &str) -> Vec<Value> {
        let sent = lock(&self.sent);
        sent.iter().filter_map(|line| line.get(name).cloned()).collect()
    }

    /// The names of the last `secrets` line, each with its source and whether it has a date.
    fn items(&self) -> Vec<(String, String, bool)> {
        let lines = self.lines("secrets");
        let items = lines.last().expect("a line")["items"]
            .as_array()
            .expect("items")
            .clone();
        items
            .iter()
            .map(|item| {
                let word = |name: &str| item[name].as_str().unwrap_or_default().to_owned();
                (word("name"), word("source"), item["since"].is_string())
            })
            .collect()
    }

    fn all(&self) -> String {
        js::stringify(&Value::Array(lock(&self.sent).clone()))
    }

    async fn stop(self) {
        self.signals.send(Signal::Interrupt);
        let code = tokio::time::timeout(Duration::from_secs(60), self.running)
            .await
            .expect("it ends")
            .expect("no panic");
        assert_eq!(code, Ok(0));
    }
}

fn target(name: &str, more: Value) -> Value {
    let mut target = json!({ "name": name, "allow": ["say *"] });
    let fields = more.as_object().expect("fields").clone();
    target.as_object_mut().expect("fields").extend(fields);
    target
}

fn item(name: &str, source: &str, since: bool) -> (String, String, bool) {
    (name.to_owned(), source.to_owned(), since)
}

// The keychain stand-in is that of Linux.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn names_sources_and_dates_of_every_source_and_no_value_at_the_start_and_after_reconnects() {
    let value = |name: &str| format!("{name}-{MARK}");
    let targets = [
        target("a1", json!({ "tokenEnv": "VAR_TOK" })),
        target("a2", json!({ "tokenEnv": "CMD_TOK" })),
        target("a3", json!({ "tokenEnv": "STORE_TOK" })),
        target("a4", json!({ "tokenEnv": "TYPED_TOK" })),
        target("a5", json!({ "review": { "reviewer": "r1", "policy": "only reads" } })),
    ];
    let mut world = World::new(
        "told",
        &targets,
        &["CMD_TOK"],
        &[("VAR_TOK", &value("env")), ("REV_KEY", &value("review"))],
    );
    std::fs::write(world.at("value"), value("command")).expect("written");
    let given = world.at("value");
    world.env.insert("FAKE_SECRET_OUT_FILE".into(), given);
    world.keychain();
    world.remember("STORE_TOK", &value("store")).await;
    let session = Session::begin(&world, vec![("TYPED_TOK", value("typed"))]);
    session.ready().await;

    // Told once, after the project line, with the names of this project only.
    assert_eq!(session.lines("secrets").len(), 1);
    let first: Vec<String> = lock(&session.sent)
        .iter()
        .take(3)
        .filter_map(|line| line.as_object()?.keys().next().cloned())
        .collect();
    assert_eq!(first, ["project", "secrets", "remembered"]);
    assert_eq!(session.lines("secrets")[0]["project"], Value::Null);
    let mut items = session.items();
    items.sort();
    assert_eq!(
        items,
        [
            item("CMD_TOK", "command", false),
            item("REV_KEY", "env", false),
            item("STORE_TOK", "store", true),
            item("TYPED_TOK", "typed", true),
            item("VAR_TOK", "env", false),
        ]
    );
    // The store: its names once, with the date of each, the typed one included.
    let remembered = session.lines("remembered");
    assert_eq!(remembered.len(), 1);
    let names: Vec<&str> = remembered[0]
        .as_array()
        .expect("a list")
        .iter()
        .inspect(|one| assert!(one["since"].is_string()))
        .filter_map(|one| one["name"].as_str())
        .collect();
    assert_eq!(names, ["STORE_TOK", "TYPED_TOK"]);
    assert!(!session.all().contains(MARK), "{}", session.all());

    for name in ["a1", "a2", "a3", "a4"] {
        session.reconnect(name).await;
    }
    let lines = session.lines("secrets");
    assert_eq!(lines.len(), 5);
    for line in &lines {
        assert_eq!(
            line["items"].as_array().map(Vec::len),
            Some(5),
            "every name stays in each line"
        );
    }
    assert_eq!(session.lines("remembered").len(), 1, "once, not at a reconnect");
    assert!(!session.all().contains(MARK), "{}", session.all());
    session.stop().await;
}

#[tokio::test]
async fn a_user_name_and_a_key_file_stay_off_the_page_and_no_store_is_an_empty_list() {
    let token = format!("env-{MARK}");
    let user = format!("user-{MARK}");
    let key = format!("/tmp/ksl-{}-key-{MARK}", tmp_names::tag());
    std::fs::write(&key, format!("file-{MARK}")).expect("written");
    let targets = [target(
        "u1",
        json!({ "tokenEnv": "PASS_TOK", "userEnv": "THE_USER", "keyFile": key }),
    )];
    let world = World::new("told-user", &targets, &[], &[("PASS_TOK", &token), ("THE_USER", &user)]);
    let session = Session::begin(&world, Vec::new());
    session.ready().await;
    assert_eq!(session.items(), [item("PASS_TOK", "env", false)]);
    assert_eq!(session.lines("remembered"), [json!([])]);
    session.reconnect("u1").await;
    assert_eq!(session.lines("secrets").len(), 2);
    assert_eq!(session.items(), [item("PASS_TOK", "env", false)]);
    for text in [MARK, "THE_USER"] {
        assert!(!session.all().contains(text), "{}", session.all());
    }
    session.stop().await;
    std::fs::remove_file(key).ok();
}

#[tokio::test]
async fn a_locked_store_gives_null_and_asks_nothing() {
    let targets = [target("a1", json!({ "tokenEnv": "VAR_TOK" }))];
    let mut world = World::new("told-locked", &targets, &[], &[("VAR_TOK", "made-up-value")]);
    // No keychain at all, so that the store is under a passphrase also on a Mac.
    world
        .env
        .insert("KSPROXY_SECURITY".into(), "/nonexistent/security".into());
    // A store under a passphrase that holds an item: its key is never read in `start`.
    let terminal = Arc::new(Asked {
        answers: vec![("passphrase", "made-up passphrase".to_owned())],
        ..Asked::default()
    });
    let settings = ksp_secrets::vault_access::Settings {
        scrypt: ksp_secrets::vault_access::Numbers { n: 1024, r: 8, p: 1 },
        ..Default::default()
    };
    let store = VaultAccess::with(world.env.clone(), Arc::new(Passphrase(terminal)), settings).expect("a store");
    store.write("secret", "OLD_TOK", &json!("old")).await.expect("written");
    let session = Session::begin(&world, Vec::new());
    session.ready().await;
    assert_eq!(session.lines("remembered"), [Value::Null]);
    assert!(lock(&session.terminal.asked).is_empty(), "no question of any kind");
    assert!(!session.all().contains("OLD_TOK"));
    session.stop().await;
}

// Answers every question of the store with one passphrase.
struct Passphrase(Arc<Asked>);

struct PassTurn;

impl Turn for PassTurn {
    fn ask<'a>(&'a mut self, _: &'a str, _: Option<Stop>) -> Boxed<'a, Typed> {
        Box::pin(async { Typed::Text("made-up passphrase".to_owned()) })
    }
    fn note(&mut self, _: &str) {}
    fn ended(&self) -> bool {
        false
    }
}

impl Exclusive for Passphrase {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        self.0.run(work)
    }
}

impl OwnerTerminal for Passphrase {
    fn can_ask(&self) -> bool {
        true
    }
    fn exclusive(&self, _: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        Box::pin(async { Box::new(PassTurn) as Box<dyn Turn> })
    }
    fn note(&self, _: &str) {}
    fn ctrl_c_cancels<'a>(
        &'a self,
        _: Option<Stop>,
        _: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        work
    }
    fn stop(&self) {}
    fn stopped(&self) -> bool {
        false
    }
}

// The new source shows after a reconnect: a name that was missing is now the store's, and the others stay.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn after_a_reconnect_the_new_source_shows() {
    let targets = [
        target("a1", json!({ "tokenEnv": "FIRST_TOK", "needs": true })),
        target("a2", json!({ "tokenEnv": "SECOND_TOK", "needs": true })),
    ];
    let mut world = World::new("told-new", &targets, &[], &[("FIRST_TOK", "made-up-value")]);
    world.keychain();
    let session = Session::begin(&world, Vec::new());
    session.ready().await;
    assert_eq!(session.items(), [item("FIRST_TOK", "env", false)]);
    let since = |session: &Session| {
        let lines = session.lines("secrets");
        let last = lines.last().expect("a line")["items"][1]["since"].as_str();
        last.expect("a date").to_owned()
    };
    world.remember("SECOND_TOK", "made-up-value").await;
    session.reconnect("a2").await;
    assert_eq!(session.lines("secrets").len(), 2);
    assert_eq!(
        session.items(),
        [item("FIRST_TOK", "env", false), item("SECOND_TOK", "store", true)]
    );
    // The same name read again from the store with a newer date replaces the older one.
    let older = since(&session);
    tokio::time::sleep(Duration::from_millis(20)).await;
    world.remember("SECOND_TOK", "made-up-value").await;
    session.reconnect("a2").await;
    assert!(since(&session) > older);
    session.stop().await;
}
