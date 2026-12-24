//! Stand-ins for the traits, for the tests of one part alone: the names and tools of the 17 kinds of src/kinds/index.js, as they are there,
//! with the log text of those whose call is an object, the whole test kind `echo`, and the work of the parts ssh,
//! secrets and wire.

use crate::allowlist::{Allow, AllowError, decide, describe_allow, tokenize_ssh_command};
use crate::broker::CallAnswer;
use crate::checks::{Checked, check_allow, check_keys};
use crate::exec::minimal_env;
use crate::js;
use crate::opening_line::Exclusive;
use crate::own::{default_label, intern};
use crate::traits::{
    Boxed, CommandCtx, Decided, Detail, Kind, Kinds, Master, MasterOpen, Names, OpenCtx, OpenFailed, Opened, PlaceFile,
    RecordCtx, SecretFiles, SessionLink, Spawn, SshConnections, Tool, ValidateCtx,
};
use crate::traits::{CallOptions, OwnerTerminal, Reviewed, Stop, Store, StoreRead, Turn, Typed};
use crate::{Env, Object};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

type LogText = fn(&Object) -> String;

struct StandIn {
    names: &'static Names,
    tool: &'static Tool,
    detail: Option<LogText>,
    /// Of a kind of the owner: the description that it has.
    own: Option<Option<&'static str>>,
}

impl Kind for StandIn {
    fn names(&self) -> &'static Names {
        self.names
    }

    fn base_key(&self) -> &'static str {
        if self.own.is_some() { "command" } else { self.names.key }
    }

    // As the command kind gives it, for the names and the tool alone.
    fn own_kind(
        &self,
        name: &str,
        label: Option<&str>,
        description: Option<&str>,
        _definition: &Object,
    ) -> Option<Arc<dyn Kind>> {
        if self.names.key != "command" {
            return None;
        }
        let key = intern(name);
        let names = Names {
            key,
            flag: None,
            label: intern(label.unwrap_or(&default_label(name))),
            word: key,
            noun: intern(&format!("{key} target")),
            count_noun: intern(&format!("{key} target(s)")),
        };
        let tool = Tool {
            name: intern(&format!("{key}_exec")),
            name_key: "target",
            detail_key: "command",
            detail: Detail::Text,
        };
        Some(Arc::new(StandIn {
            names: Box::leak(Box::new(names)),
            tool: Box::leak(Box::new(tool)),
            detail: None,
            own: Some(description.map(intern)),
        }))
    }

    fn own_description(&self) -> Option<&str> {
        self.own.flatten()
    }

    fn tool(&self) -> &'static Tool {
        self.tool
    }

    // A stand-in has the names, the tool and the log text of its kind; the rest says as little as it can.
    fn definition(&self) -> Value {
        serde_json::json!({"name": self.tool.name})
    }

    fn tool_bullet(&self) -> &'static str {
        self.tool.name
    }

    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }

    fn validate(&self, entry: &Object, _place: &str, _ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        Ok(entry.clone())
    }

    fn opening_message(&self, _target: &Object, _extra_ca_bundle: Option<&str>) -> String {
        String::new()
    }

    fn open<'a>(&'a self, target: &'a Object, _ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            Ok(Opened {
                target: target.clone(),
                ..Opened::default()
            })
        })
    }

    fn record(&self, opened: &Opened, _ctx: &RecordCtx<'_>) -> Object {
        opened.target.clone()
    }

    fn down_message(&self, _session_target: &Object, state: &str, _opened: &Opened) -> String {
        state.to_owned()
    }

    fn back_message(&self) -> &'static str {
        ""
    }

    fn decide(&self, _target: &Object, _input: &Value, _env: &Env) -> Decided {
        Decided::from(AllowError::new("a stand-in decides nothing", "stand-in"))
    }

    fn agent_section(&self, _session_target: &Object) -> String {
        String::new()
    }

    fn detail_text(&self, recorded: &Object) -> Option<String> {
        self.detail.map(|detail| detail(recorded))
    }
}

macro_rules! kind {
    ([$key:literal, $flag:expr, $label:literal, $word:literal, $noun:literal, $count:literal],
     [$tool:literal, $name_key:literal, $detail_key:literal, $form:expr], $detail:expr) => {
        Arc::new(StandIn {
            names: &Names {
                key: $key,
                flag: $flag,
                label: $label,
                word: $word,
                noun: $noun,
                count_noun: $count,
            },
            tool: &Tool {
                name: $tool,
                name_key: $name_key,
                detail_key: $detail_key,
                detail: $form,
            },
            detail: $detail,
            own: None,
        })
    };
}

fn text<'a>(recorded: &'a Object, key: &str) -> Option<&'a str> {
    recorded.get(key).and_then(Value::as_str)
}

fn request(recorded: &Object) -> String {
    let (Some(method), Some(path)) = (text(recorded, "method"), text(recorded, "path")) else {
        return "(invalid)".into();
    };
    let query = text(recorded, "query")
        .filter(|q| !q.is_empty())
        .map_or_else(String::new, |q| format!("?{q}"));
    let body = if recorded.get("body") == Some(&Value::Bool(true)) {
        " +body"
    } else {
        ""
    };
    format!("{method} {path}{query}{body}")
}

fn command(recorded: &Object) -> String {
    let Some(command) = text(recorded, "command") else {
        return "(invalid)".into();
    };
    text(recorded, "collection").map_or_else(|| command.into(), |collection| format!("{command} {collection}"))
}

// The arguments as they are written; the mcp part sorts and cuts them.
fn tool_call(recorded: &Object) -> String {
    let Some(tool) = text(recorded, "tool") else {
        return "(invalid)".into();
    };
    let arguments = recorded
        .get("arguments")
        .filter(|a| a.as_object().is_some_and(|a| !a.is_empty()));
    arguments.map_or_else(
        || tool.into(),
        |arguments| format!("{tool} {}", js::stringify(arguments)),
    )
}

/// The kinds in the order of src/kinds/index.js.
pub fn kinds() -> Kinds {
    Kinds(vec![
        kind!(
            ["ssh", Some("ssh"), "ssh", "ssh", "ssh server", "server(s)"],
            ["ssh_exec", "server", "command", Detail::Text],
            None
        ),
        kind!(
            ["kubernetes", Some("kube"), "kube", "kube", "cluster", "cluster(s)"],
            ["kubectl", "cluster", "args", Detail::Words],
            None
        ),
        kind!(
            ["local", Some("local"), "loc", "local", "local target", "folder(s)"],
            ["local_exec", "target", "command", Detail::Text],
            None
        ),
        kind!(
            ["http", Some("http"), "http", "http", "http target", "http target(s)"],
            ["http_request", "target", "request", Detail::Object],
            Some(request as LogText)
        ),
        kind!(
            [
                "command",
                Some("command"),
                "cmd",
                "command",
                "command target",
                "command target(s)"
            ],
            ["command_exec", "target", "command", Detail::Text],
            None
        ),
        kind!(
            [
                "elasticsearch",
                Some("es"),
                "es",
                "elasticsearch",
                "elasticsearch target",
                "elasticsearch target(s)"
            ],
            ["elasticsearch_request", "target", "request", Detail::Object],
            Some(request as LogText)
        ),
        kind!(
            [
                "rabbitmq",
                Some("mq"),
                "mq",
                "rabbitmq",
                "rabbitmq target",
                "rabbitmq target(s)"
            ],
            ["rabbitmq_request", "target", "request", Detail::Object],
            Some(request as LogText)
        ),
        kind!(
            [
                "redis",
                Some("redis"),
                "rds",
                "redis",
                "redis target",
                "redis target(s)"
            ],
            ["redis_command", "target", "command", Detail::Text],
            None
        ),
        kind!(
            [
                "postgres",
                Some("pg"),
                "pg",
                "postgres",
                "postgres target",
                "postgres target(s)"
            ],
            ["postgres_query", "target", "query", Detail::Text],
            None
        ),
        kind!(
            ["mysql", Some("mysql"), "my", "mysql", "mysql target", "mysql target(s)"],
            ["mysql_query", "target", "query", Detail::Text],
            None
        ),
        kind!(
            ["sqlite", None, "sqlt", "sqlite", "sqlite target", "sqlite target(s)"],
            ["sqlite_query", "target", "query", Detail::Text],
            None
        ),
        kind!(
            ["oracle", None, "ora", "oracle", "oracle target", "oracle target(s)"],
            ["oracle_query", "target", "query", Detail::Text],
            None
        ),
        kind!(
            [
                "mongodb",
                Some("mongo"),
                "mgo",
                "mongodb",
                "mongodb target",
                "mongodb target(s)"
            ],
            ["mongodb_command", "target", "request", Detail::Object],
            Some(command as LogText)
        ),
        kind!(
            [
                "kafka",
                Some("kafka"),
                "kfk",
                "kafka",
                "kafka target",
                "kafka target(s)"
            ],
            ["kafka_exec", "target", "command", Detail::Text],
            None
        ),
        kind!(
            [
                "cassandra",
                None,
                "cass",
                "cassandra",
                "cassandra target",
                "cassandra target(s)"
            ],
            ["cassandra_query", "target", "query", Detail::Text],
            None
        ),
        kind!(
            ["mcp", None, "mcp", "mcp", "MCP server", "MCP server(s)"],
            ["mcp_call", "target", "request", Detail::Object],
            Some(tool_call as LogText)
        ),
        kind!(
            ["mssql", None, "ms", "mssql", "mssql target", "mssql target(s)"],
            ["mssql_query", "target", "query", Detail::Text],
            None
        ),
    ])
}

/// test/fixtures/kind-echo.js: a test-only kind that uses the parts of a kind that every kind uses.
pub struct EchoKind;

impl Kind for EchoKind {
    fn names(&self) -> &'static Names {
        &Names {
            key: "echo",
            flag: Some("echo"),
            label: "echo",
            word: "echo",
            noun: "echo target",
            count_noun: "echo target(s)",
        }
    }

    fn tool(&self) -> &'static Tool {
        &Tool {
            name: "echo_exec",
            name_key: "target",
            detail_key: "command",
            detail: Detail::Text,
        }
    }

    fn definition(&self) -> Value {
        json!({
            "name": "echo_exec",
            "description": "Print the words of one allowed command.",
            "inputSchema": {
                "type": "object",
                "required": ["target", "command"],
                "additionalProperties": false,
                "properties": {
                    "target": {"type": "string", "description": "Target name from list_targets"},
                    "command": {"type": "string", "description": "Command words, separated by spaces"},
                    "timeout_seconds": {"type": "integer", "minimum": 1, "maximum": 600, "default": 60},
                },
            },
        })
    }

    fn tool_bullet(&self) -> &'static str {
        "- `echo_exec { target, command, timeout_seconds? }` - print the words of an allowed command."
    }

    fn sample(&self) -> Vec<Object> {
        let sample = json!({"name": "say", "description": "prints the words it is given", "allow": ["say *"]});
        sample.as_object().cloned().into_iter().collect()
    }

    fn validate(&self, entry: &Object, place: &str, _ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        check_keys(entry, &["name", "description", "allow"], place)?;
        let allow = match check_allow(entry, place, true, false)? {
            Allow::Any => json!("any"),
            Allow::Rules(rules) => json!(rules),
        };
        let mut target = Object::new();
        target.insert("kind".into(), "echo".into());
        target.insert("name".into(), field(entry, "name"));
        let description = entry.get("description").filter(|value| !value.is_null());
        target.insert("description".into(), description.cloned().unwrap_or_else(|| "".into()));
        target.insert("allow".into(), allow);
        Ok(target)
    }

    fn opening_message(&self, target: &Object, _extra_ca_bundle: Option<&str>) -> String {
        format!("prints the words of {}", shown(target, "name"))
    }

    fn open<'a>(&'a self, target: &'a Object, _ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            Ok(Opened {
                target: target.clone(),
                ..Opened::default()
            })
        })
    }

    fn record(&self, opened: &Opened, _ctx: &RecordCtx<'_>) -> Object {
        let mut record = Object::new();
        record.insert("kind".into(), "echo".into());
        for key in ["name", "description", "allow"] {
            record.insert(key.into(), field(&opened.target, key));
        }
        record.insert("state".into(), "up".into());
        record
    }

    fn down_message(&self, _session_target: &Object, _state: &str, _opened: &Opened) -> String {
        "echo is gone".to_owned()
    }

    fn back_message(&self) -> &'static str {
        "echo is back"
    }

    fn decide(&self, target: &Object, input: &Value, _env: &Env) -> Decided {
        let words = match tokenize_ssh_command(&js::to_text(input)) {
            Ok(words) => words,
            Err(error) => return error.into(),
        };
        // A list that cannot be read allows nothing.
        let allow = Allow::read(&field(target, "allow")).unwrap_or_else(|_| Allow::Rules(Vec::new()));
        let ruled = decide(&words, &allow);
        let command = ruled.is_allowed().then(|| words.join(" "));
        Decided {
            command,
            ..ruled.into()
        }
    }

    // The JavaScript runs Node to print the words; `/bin/echo` does the same here.
    fn command(&self, _session_target: &Object, decided: &Decided, ctx: &CommandCtx<'_>) -> Result<Spawn, String> {
        let words = decided.command.as_deref().unwrap_or_default().split(' ');
        Ok(Spawn {
            program: "/bin/echo".to_owned(),
            args: words.map(str::to_owned).collect(),
            env: minimal_env(ctx.env, &Env::default(), true),
            ..Spawn::default()
        })
    }

    fn agent_section(&self, session_target: &Object) -> String {
        let name = shown(session_target, "name");
        let allow = Allow::read(&field(session_target, "allow")).unwrap_or_else(|_| Allow::Rules(Vec::new()));
        format!(
            "### echo target `{name}`\n- Tool: `echo_exec` with `target: \"{name}\"`; allowed commands: {}",
            describe_allow(&allow)
        )
    }
}

fn field(object: &Object, key: &str) -> Value {
    object.get(key).cloned().unwrap_or(Value::Null)
}

fn shown(object: &Object, key: &str) -> String {
    js::to_text(&field(object, key))
}

/// Shared connections that are none: what was asked is kept, and every connection opens and answers.
#[derive(Default)]
pub struct StandInSsh {
    asked: Mutex<Vec<String>>,
}

impl StandInSsh {
    /// What was asked so far.
    pub fn done(&self) -> Vec<String> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn note(&self, what: String) {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner).push(what);
    }
}

impl SshConnections for StandInSsh {
    fn open_master<'a>(&'a self, open: MasterOpen<'a>, _env: &'a Env) -> Boxed<'a, Result<Master, OpenFailed>> {
        self.note(format!("open {}", open.host));
        Box::pin(async { Ok(Master::default()) })
    }

    fn close_master<'a>(&'a self, _socket: &'a str, host: &'a str, _pid: Option<i32>, _env: &'a Env) -> Boxed<'a, ()> {
        self.note(format!("close {host}"));
        Box::pin(async {})
    }

    fn check_master<'a>(&'a self, _socket: &'a str, host: &'a str, _env: &'a Env) -> Boxed<'a, bool> {
        self.note(format!("check {host}"));
        Box::pin(async { true })
    }
}

/// A store that is kept in memory: every thing was written at the same time, and an item is at
/// `/private/store/KIND.NAME`.
#[derive(Default)]
pub struct StandInStore {
    items: Mutex<BTreeMap<(String, String), Value>>,
}

impl Store for StandInStore {
    fn read<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, StoreRead> {
        let items = self.items.lock().unwrap_or_else(PoisonError::into_inner);
        let found = items
            .get(&(kind.to_owned(), name.to_owned()))
            .map_or(StoreRead::Missing, |value| StoreRead::Value {
                value: value.clone(),
                written: "2026-01-01T00:00:00.000Z".to_owned(),
            });
        Box::pin(async { found })
    }

    fn write<'a>(&'a self, kind: &'a str, name: &'a str, value: &'a Value) -> Boxed<'a, Result<(), String>> {
        let mut items = self.items.lock().unwrap_or_else(PoisonError::into_inner);
        items.insert((kind.to_owned(), name.to_owned()), value.clone());
        Box::pin(async { Ok(()) })
    }

    fn item_path<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, Result<String, String>> {
        let path = format!("/private/store/{kind}.{name}");
        Box::pin(async { Ok(path) })
    }
}

/// Private files that are not written: a placed value is at `/private/TARGET.KEY`.
#[derive(Default)]
pub struct StandInFiles {
    placed: Mutex<Vec<String>>,
}

impl SecretFiles for StandInFiles {
    fn place<'a>(&'a self, file: PlaceFile<'a>) -> Boxed<'a, Result<String, String>> {
        let made = format!("/private/{}.{}", file.target, file.key);
        self.placed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(made.clone());
        Box::pin(async { Ok(made) })
    }

    fn hide(&self, text: &str) -> String {
        let hidden = |out: String, made: &String| out.replace(made.as_str(), "[secret]");
        self.paths().iter().fold(text.to_owned(), hidden)
    }

    fn remove_target(&self, target: &str) -> bool {
        let own = format!("/private/{target}.");
        self.placed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|made| !made.starts_with(&own));
        true
    }

    fn paths(&self) -> Vec<String> {
        self.placed.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// A session that gives one answer to every call, and one to every review.
pub struct StandInLink {
    pub answer: CallAnswer,
    pub review: Reviewed,
}

impl SessionLink for StandInLink {
    fn call<'a>(
        &'a self,
        _socket: &'a str,
        _request: &'a Value,
        _wait: Duration,
        _options: CallOptions<'a>,
    ) -> Boxed<'a, CallAnswer> {
        Box::pin(async { self.answer.clone() })
    }

    fn review<'a>(
        &'a self,
        _socket: &'a str,
        _subject: &'a Value,
        _wait: Duration,
        _leave: Option<Stop>,
    ) -> Boxed<'a, Reviewed> {
        Box::pin(async { self.review.clone() })
    }
}

/// A terminal that gives the answers it was made with, in order, and keeps what was asked and said.
#[derive(Default)]
pub struct StandInTerminal {
    pub answers: Mutex<VecDeque<Typed>>,
    said: Mutex<Vec<String>>,
    turn: tokio::sync::Mutex<()>,
    stopped: AtomicBool,
}

impl StandInTerminal {
    pub fn new(answers: impl IntoIterator<Item = Typed>) -> Self {
        StandInTerminal {
            answers: Mutex::new(answers.into_iter().collect()),
            ..StandInTerminal::default()
        }
    }

    /// Each prompt and note so far.
    pub fn said(&self) -> Vec<String> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Exclusive for StandInTerminal {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        Box::pin(async move {
            let waited = self.turn.try_lock().is_err();
            let _turn = self.turn.lock().await;
            work(waited);
        })
    }
}

impl OwnerTerminal for StandInTerminal {
    fn can_ask(&self) -> bool {
        true
    }

    fn exclusive(&self, _hidden: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        Box::pin(async {
            let held = self.turn.lock().await;
            Box::new(StandInTurn {
                terminal: self,
                _held: held,
            }) as Box<dyn Turn + '_>
        })
    }

    fn note(&self, text: &str) {
        self.said
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(text.to_owned());
    }

    fn ctrl_c_cancels<'a>(
        &'a self,
        _stop: Option<Stop>,
        _before_block: Option<Arc<dyn Fn() + Send + Sync>>,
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

// One turn of the stand-in terminal.
struct StandInTurn<'a> {
    terminal: &'a StandInTerminal,
    _held: tokio::sync::MutexGuard<'a, ()>,
}

impl Turn for StandInTurn<'_> {
    fn ask<'a>(&'a mut self, prompt: &'a str, _stop: Option<Stop>) -> Boxed<'a, Typed> {
        Box::pin(async move {
            if self.ended() {
                return Typed::Cancelled;
            }
            self.terminal.note(prompt);
            let mut answers = self.terminal.answers.lock().unwrap_or_else(PoisonError::into_inner);
            answers.pop_front().unwrap_or(Typed::Cancelled)
        })
    }

    fn note(&mut self, text: &str) {
        if !self.ended() {
            self.terminal.note(text);
        }
    }

    fn ended(&self) -> bool {
        self.terminal.stopped()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traits::Certainty;
    use std::collections::BTreeSet;

    fn object(value: Value) -> Object {
        value.as_object().cloned().unwrap_or_default()
    }

    fn validate(entry: Value) -> Checked<Object> {
        let (reviewers, mut seen_ports) = (Object::new(), BTreeSet::new());
        let ctx = &mut ValidateCtx {
            reviewers: &reviewers,
            seen_ports: &mut seen_ports,
        };
        EchoKind.validate(&object(entry), "echo \"say\"", ctx)
    }

    #[tokio::test]
    async fn the_stand_ins_of_other_parts_answer() {
        let ssh = StandInSsh::default();
        let env = Env::default();
        let open = MasterOpen {
            socket: "s",
            host: "web1",
            extra: &[],
            identity_file: None,
            options: &[],
            stop: None,
            batch: false,
            login: None,
            hide: Arc::new(str::to_owned),
        };
        assert_eq!(ssh.open_master(open, &env).await, Ok(Master::default()));
        assert!(ssh.check_master("s", "web1", &env).await);
        ssh.close_master("s", "web1", None, &env).await;
        assert_eq!(ssh.done(), ["open web1", "check web1", "close web1"]);
        let files = StandInFiles::default();
        let file = PlaceFile {
            target: "web1",
            key: "identityFile",
            value: "secret KEY",
            secrets: &env,
            stop: None,
        };
        assert_eq!(files.place(file).await, Ok("/private/web1.identityFile".to_owned()));
        assert_eq!(files.paths(), ["/private/web1.identityFile"]);
        assert_eq!(files.hide("at /private/web1.identityFile"), "at [secret]");
        let other = PlaceFile {
            target: "web10",
            key: "identityFile",
            value: "secret KEY",
            secrets: &env,
            stop: None,
        };
        files.place(other).await.unwrap();
        assert!(files.remove_target("web1"));
        assert_eq!(files.paths(), ["/private/web10.identityFile"]);
        let answer = CallAnswer {
            answer: crate::broker::Answer {
                text: "done".into(),
                is_error: false,
            },
            not_sent: None,
        };
        let link = StandInLink {
            answer: answer.clone(),
            review: Reviewed::Not {
                short: "model refused".into(),
            },
        };
        let (request, options) = (json!({}), CallOptions::default());
        assert_eq!(link.call("/s", &request, Duration::ZERO, options).await, answer);
        assert_eq!(link.review("/s", &request, Duration::ZERO, None).await, link.review);
        assert_eq!(
            (Certainty::Sure.as_str(), Certainty::Likely.as_str()),
            ("sure", "likely")
        );
    }

    // test/kind-contract.js: the names, the tool and the sample
    #[test]
    fn echo_keeps_the_contract() {
        let names = EchoKind.names();
        assert!(names.label.len() <= 4 && names.flag == Some("echo"));
        assert_eq!(EchoKind.definition()["name"], EchoKind.tool().name);
        assert!(EchoKind.tool_bullet().contains(EchoKind.tool().name));
        for entry in EchoKind.sample() {
            validate(entry.into()).unwrap();
        }
    }

    // test/kinds-echo.test.js
    #[test]
    fn echo_validates_decides_and_runs() {
        let target = validate(json!({"name": "say", "allow": ["say *"]})).unwrap();
        assert_eq!(
            Value::from(target.clone()),
            json!({"kind": "echo", "name": "say", "description": "", "allow": ["say *"]})
        );
        assert!(
            validate(json!({"name": "say", "allow": ["say *"], "host": "web1"}))
                .unwrap_err()
                .0
                .starts_with("echo \"say\"")
        );
        assert_eq!(EchoKind.opening_message(&target, None), "prints the words of say");
        let env: Env = [("PATH".to_owned(), "/usr/bin:/bin".to_owned())].into_iter().collect();
        let decided = EchoKind.decide(&target, &json!("say  hello"), &env);
        assert!(decided.is_allowed());
        assert_eq!(decided.command.as_deref(), Some("say hello"));
        for (input, short) in [(json!("rm x"), false), (json!("say 'x"), true)] {
            let refused = EchoKind.decide(&target, &input, &env);
            assert!(!refused.is_allowed() && refused.command.is_none(), "{input} {short}");
        }
        let ctx = CommandCtx {
            dir: "/nowhere",
            env: &env,
            session: &target,
            input: &json!("say hello"),
        };
        let spawn = EchoKind.command(&target, &decided, &ctx).unwrap();
        let out = crate::exec::command(&spawn.program, &spawn.env)
            .args(&spawn.args)
            .output();
        assert_eq!(out.unwrap().stdout, b"say hello\n");
        assert!(
            EchoKind.agent_section(&target).starts_with(
                "### echo target `say`\n- Tool: `echo_exec` with `target: \"say\"`; allowed commands: say *"
            )
        );
        let opened = Opened {
            target: target.clone(),
            ..Opened::default()
        };
        let ctx = RecordCtx {
            env: &env,
            selected: &[],
            secret_files: &[],
            reviewed: false,
        };
        assert_eq!(
            crate::js::stringify(&EchoKind.record(&opened, &ctx).into()),
            r#"{"kind":"echo","name":"say","description":"","allow":["say *"],"state":"up"}"#
        );
        assert_eq!(
            (EchoKind.down_message(&target, "gone", &opened), EchoKind.back_message()),
            ("echo is gone".to_owned(), "echo is back")
        );
    }

    #[tokio::test]
    async fn the_stand_ins_say_as_little_as_they_can() {
        let (env, mut ports) = (Env::default(), BTreeSet::new());
        for kind in kinds().iter() {
            let name = kind.tool().name;
            assert_eq!(
                (kind.definition()["name"].as_str(), kind.tool_bullet()),
                (Some(name), name)
            );
            let target = object(json!({"name": "a"}));
            let ctx = &mut ValidateCtx {
                reviewers: &Object::new(),
                seen_ports: &mut ports,
            };
            assert_eq!(kind.validate(&target, "a", ctx), Ok(target.clone()));
            assert!(kind.sample().is_empty() && kind.opening_message(&target, None).is_empty());
            let opened = Opened {
                target: target.clone(),
                ..Opened::default()
            };
            let ctx = RecordCtx {
                env: &env,
                selected: &[],
                secret_files: &[],
                reviewed: false,
            };
            assert_eq!(kind.record(&opened, &ctx), target);
            assert_eq!(
                (kind.down_message(&target, "gone", &opened), kind.back_message()),
                ("gone".to_owned(), "")
            );
            assert!(kind.agent_section(&target).is_empty());
            // What a log line shows of a call that is an object, also from a log that was edited.
            for recorded in [
                json!({}),
                json!({"method": "GET", "path": "/x", "query": "a=1", "body": true}),
            ] {
                let text = kind.detail_text(&object(recorded));
                assert_eq!(text.is_some(), kind.tool().detail == Detail::Object, "{name}");
            }
        }
        for (key, recorded, shown) in [
            (
                "elasticsearch",
                json!({"method": "GET", "path": "/x", "query": "a=1", "body": true}),
                "GET /x?a=1 +body",
            ),
            ("mongodb", json!({"command": "find", "collection": "c"}), "find c"),
            ("mongodb", json!({"command": "ping"}), "ping"),
            ("mcp", json!({"tool": "t", "arguments": {"a": 1}}), "t {\"a\":1}"),
        ] {
            let list = kinds();
            let kind = list.by_key(key).unwrap();
            assert_eq!(kind.detail_text(&object(recorded)).as_deref(), Some(shown), "{key}");
        }
        let target = object(json!({"name": "say", "allow": "any"}));
        assert!(
            EchoKind
                .agent_section(&target)
                .ends_with("allowed commands: any command")
        );
        assert_eq!(
            validate(json!({"name": "say", "allow": "any"})).unwrap()["allow"],
            "any"
        );
    }

    #[tokio::test]
    async fn echo_opens_and_an_mcp_call_without_arguments_is_its_tool() {
        let list = kinds();
        let mcp = list.by_key("mcp").unwrap();
        assert_eq!(mcp.detail_text(&object(json!({"tool": "t"}))).as_deref(), Some("t"));
        assert_eq!(EchoKind.detail_text(&Object::new()), None);
        let (env, say): (Env, crate::traits::Say) = (Env::default(), Arc::new(|_, _| {}));
        let (ssh, files) = (Arc::new(StandInSsh::default()), Arc::new(StandInFiles::default()));
        let (_send, stop) = tokio::sync::watch::channel(false);
        let ctx = OpenCtx {
            env: &env,
            session_dir: "/run/x",
            secret_files: &[],
            secret_files_problem: None,
            prepared: None,
            secrets: &env,
            stop,
            say,
            ssh,
            files,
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
        let target = object(json!({"name": "say"}));
        assert_eq!(
            EchoKind.open(&target, ctx).await.map(|opened| opened.target),
            Ok(target.clone())
        );
    }

    // src/kinds/*/index.js
    #[test]
    fn the_stand_ins_have_the_names_of_the_kinds() {
        let expected = [
            (
                "ssh",
                Some("ssh"),
                "ssh",
                "ssh",
                "ssh server",
                "server(s)",
                "ssh_exec",
                "server",
                "command",
            ),
            (
                "kubernetes",
                Some("kube"),
                "kube",
                "kube",
                "cluster",
                "cluster(s)",
                "kubectl",
                "cluster",
                "args",
            ),
            (
                "local",
                Some("local"),
                "loc",
                "local",
                "local target",
                "folder(s)",
                "local_exec",
                "target",
                "command",
            ),
            (
                "http",
                Some("http"),
                "http",
                "http",
                "http target",
                "http target(s)",
                "http_request",
                "target",
                "request",
            ),
            (
                "command",
                Some("command"),
                "cmd",
                "command",
                "command target",
                "command target(s)",
                "command_exec",
                "target",
                "command",
            ),
            (
                "elasticsearch",
                Some("es"),
                "es",
                "elasticsearch",
                "elasticsearch target",
                "elasticsearch target(s)",
                "elasticsearch_request",
                "target",
                "request",
            ),
            (
                "rabbitmq",
                Some("mq"),
                "mq",
                "rabbitmq",
                "rabbitmq target",
                "rabbitmq target(s)",
                "rabbitmq_request",
                "target",
                "request",
            ),
            (
                "redis",
                Some("redis"),
                "rds",
                "redis",
                "redis target",
                "redis target(s)",
                "redis_command",
                "target",
                "command",
            ),
            (
                "postgres",
                Some("pg"),
                "pg",
                "postgres",
                "postgres target",
                "postgres target(s)",
                "postgres_query",
                "target",
                "query",
            ),
            (
                "mysql",
                Some("mysql"),
                "my",
                "mysql",
                "mysql target",
                "mysql target(s)",
                "mysql_query",
                "target",
                "query",
            ),
            (
                "sqlite",
                None,
                "sqlt",
                "sqlite",
                "sqlite target",
                "sqlite target(s)",
                "sqlite_query",
                "target",
                "query",
            ),
            (
                "oracle",
                None,
                "ora",
                "oracle",
                "oracle target",
                "oracle target(s)",
                "oracle_query",
                "target",
                "query",
            ),
            (
                "mongodb",
                Some("mongo"),
                "mgo",
                "mongodb",
                "mongodb target",
                "mongodb target(s)",
                "mongodb_command",
                "target",
                "request",
            ),
            (
                "kafka",
                Some("kafka"),
                "kfk",
                "kafka",
                "kafka target",
                "kafka target(s)",
                "kafka_exec",
                "target",
                "command",
            ),
            (
                "cassandra",
                None,
                "cass",
                "cassandra",
                "cassandra target",
                "cassandra target(s)",
                "cassandra_query",
                "target",
                "query",
            ),
            (
                "mcp",
                None,
                "mcp",
                "mcp",
                "MCP server",
                "MCP server(s)",
                "mcp_call",
                "target",
                "request",
            ),
            (
                "mssql",
                None,
                "ms",
                "mssql",
                "mssql target",
                "mssql target(s)",
                "mssql_query",
                "target",
                "query",
            ),
        ];
        let got: Vec<_> = kinds()
            .iter()
            .map(|kind| {
                let (n, t) = (kind.names(), kind.tool());
                (
                    n.key,
                    n.flag,
                    n.label,
                    n.word,
                    n.noun,
                    n.count_noun,
                    t.name,
                    t.name_key,
                    t.detail_key,
                )
            })
            .collect();
        assert_eq!(got, expected);
    }

    #[tokio::test]
    async fn the_terminal_gives_its_answers_one_turn_at_a_time() {
        use crate::traits::{OwnerTerminal, Typed};
        let secret = Typed::Text("hunter2".into());
        assert_eq!(
            format!("{secret:?} {:?} {:?}", Typed::Cancelled, Typed::TooLong),
            "Text(***) Cancelled TooLong"
        );
        let terminal = StandInTerminal::new([secret.clone(), Typed::TooLong, secret.clone()]);
        assert!(terminal.can_ask() && !terminal.stopped());
        let mut turn = terminal.exclusive(true).await;
        // A second turn waits for the end of the first.
        let second = tokio::time::timeout(Duration::from_millis(20), terminal.exclusive(false));
        assert!(second.await.is_err());
        assert_eq!(turn.ask("one: ", None).await, secret);
        turn.note("said");
        assert_eq!(turn.ask("two: ", None).await, Typed::TooLong);
        assert!(!turn.ended());
        drop(turn);
        let (_send, stop) = tokio::sync::watch::channel(false);
        assert_eq!(terminal.ask_alone("three: ", stop).await, secret);
        terminal.note("outside");
        let mut ran = false;
        terminal
            .ctrl_c_cancels(None, None, Box::pin(async { ran = true }))
            .await;
        let mut waited = None;
        terminal.run(Box::new(|w| waited = Some(w))).await;
        assert_eq!((ran, waited), (true, Some(false)));
        terminal.stop();
        let mut turn = terminal.exclusive(true).await;
        assert_eq!(
            (turn.ask("four: ", None).await, turn.ended(), terminal.stopped()),
            (Typed::Cancelled, true, true)
        );
        turn.note("not written");
        assert_eq!(terminal.said(), ["one: ", "said", "two: ", "three: ", "outside"]);
    }
    #[tokio::test]
    async fn the_stand_in_store_keeps_what_is_written() {
        let store: std::sync::Arc<dyn Store> = std::sync::Arc::new(StandInStore::default());
        assert_eq!(store.read("login", "web1").await, StoreRead::Missing);
        store
            .write("login", "web1", &json!({"token": "made-up"}))
            .await
            .unwrap();
        let StoreRead::Value { value, written } = store.read("login", "web1").await else {
            panic!("nothing kept");
        };
        assert_eq!(
            (value, written.as_str()),
            (json!({"token": "made-up"}), "2026-01-01T00:00:00.000Z")
        );
        assert_eq!(store.read("secret", "web1").await, StoreRead::Missing);
        assert_eq!(
            store.item_path("login", "web1").await,
            Ok("/private/store/login.web1".into())
        );
    }
}
