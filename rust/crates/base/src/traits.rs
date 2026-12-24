//! The interfaces between the parts (rust/INTERFACES.md): a kind of target, with every field of docs/KINDS.md, and the
//! work of one part that another uses.

use crate::allowlist::{self, AllowError, count_rules};
use crate::broker::CallAnswer;
use crate::checks::Checked;
use crate::opening_line::Exclusive;
use crate::refs::{is_secret_ref, secret_name_of};
use crate::spans::Places;
use crate::{Env, Object};
use serde_json::Value;
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::watch;

/// The future of a trait function, which `dyn` can hold.
pub type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The names of a kind, as docs/KINDS.md lists them.
#[derive(Debug)]
pub struct Names {
    /// The inventory key, and `kind` in the session file.
    pub key: &'static str,
    /// `--<flag>` of start and doctor, or none.
    pub flag: Option<&'static str>,
    /// The kind column of a log line, at most 4 signs.
    pub label: &'static str,
    /// The word of `REFUSED (<word> <name>)`.
    pub word: &'static str,
    /// The word of `unknown <noun> "x"`.
    pub noun: &'static str,
    /// The word of the menu hint, such as "cluster(s)".
    pub count_noun: &'static str,
}

/// The form of the call of a tool (`detailIsArray`, `detailShape`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    /// One argument, a text (`command`).
    Text,
    /// One argument, a list of words that is not empty (`args`).
    Words,
    /// An object of every argument but the target and the time limit (`detailShape: "object"`); such a kind has
    /// `audited_detail` and `detail_text`.
    Object,
}

/// The MCP tool of a kind.
#[derive(Debug)]
pub struct Tool {
    pub name: &'static str,
    /// The argument that names the target.
    pub name_key: &'static str,
    /// The argument that holds the call, and the field of the audit entry that records it.
    pub detail_key: &'static str,
    /// What the call is.
    pub detail: Detail,
}

/// Turns true when the work has to stop: Ctrl-C, a signal, a time limit. The `AbortSignal` of the JavaScript.
pub type Stop = watch::Receiver<bool>;

/// `ctx.say(text, how)`: one line about the target. The flag is `how.output`: the line repeats another program.
pub type Say = Arc<dyn Fn(&str, bool) + Send + Sync>;

/// A function that takes one text: an address to open, or a reason.
pub type Hook = Arc<dyn Fn(&str) + Send + Sync>;

/// Ends when `stop` turns true, at once when it is true already. A sender that is gone without having said true is no
/// stop: the wait then never ends, so put it beside the work in `select!`.
pub async fn stopped(mut stop: Stop) {
    if stop.wait_for(|stop| *stop).await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// What `decide` of a kind answers: the answer of the rules, and what the kind keeps for `command` or `perform`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decided {
    // After a review the core takes `reviewed()`: redis tells a reviewed call by `command` being there.
    pub ruled: allowlist::Decision,
    /// The words of the call: what a reviewer is sent, and what `perform` runs.
    pub argv: Option<Vec<String>>,
    /// Why the words are not sent to the reviewer.
    pub not_reviewed: Option<String>,
    /// The command line that is sent (ssh).
    pub command: Option<String>,
    /// What is written before the command line (ssh).
    pub prefix: Option<String>,
    /// What the kind tells its own `perform` (the SQL kinds).
    pub run: Object,
}

impl Decided {
    pub fn is_allowed(&self) -> bool {
        self.ruled.is_allowed()
    }

    /// The object that `decide` of the JavaScript gives, for the recorded answers.
    pub fn to_json(&self) -> Value {
        let Value::Object(mut out) = self.ruled.to_json() else {
            return Value::Null;
        };
        // An allowed decision of ssh and local is built with the trace last.
        let last = self.is_allowed().then(|| out.shift_remove("trace")).flatten();
        let run = (!self.run.is_empty()).then(|| Value::from(self.run.clone()));
        let text = |value: &Option<String>| value.clone().map(Value::from);
        let (command, prefix) = (text(&self.command), text(&self.prefix));
        let argv = self.argv.clone().map(Value::from);
        let not_reviewed = text(&self.not_reviewed);
        // ssh writes its prefix after the words of a refused call, and after the command of an allowed one.
        let (before, after) = if self.is_allowed() {
            (prefix, None)
        } else {
            (None, prefix)
        };
        let fields = [
            ("command", command),
            ("prefix", before),
            ("run", run),
            ("argv", argv),
            ("notReviewed", not_reviewed),
            ("prefix", after),
            ("trace", last),
        ];
        for (key, value) in fields {
            if let Some(value) = value {
                out.insert(key.to_owned(), value);
            }
        }
        out.into()
    }

    /// The decision that the core makes after a reviewer approved the call: the rule is "review", the words are joined
    /// to the command, the prefix stays, and `run` and `not_reviewed` are gone.
    pub fn reviewed(&self) -> Decided {
        let ruled = allowlist::Decision::Allowed {
            rule: "review".to_owned(),
            trace: None,
        };
        Decided {
            argv: self.argv.clone(),
            command: self.argv.as_ref().map(|words| words.join(" ")),
            prefix: self.prefix.clone(),
            ..ruled.into()
        }
    }
}

impl From<allowlist::Decision> for Decided {
    fn from(ruled: allowlist::Decision) -> Self {
        Decided {
            ruled,
            argv: None,
            not_reviewed: None,
            command: None,
            prefix: None,
            run: Object::new(),
        }
    }
}

/// A call that could not be read into words is refused with the text of the reader.
impl From<AllowError> for Decided {
    fn from(error: AllowError) -> Self {
        let trace = None;
        allowlist::Decision::Refused(allowlist::Refused {
            reason: error.message,
            short: error.short,
            trace,
            ..allowlist::Refused::default()
        })
        .into()
    }
}

/// What a brokered call gave (`perform`).
#[derive(Default)]
pub struct Performed {
    pub exit_code: Option<i32>,
    /// The decoded text: the log records its size.
    pub stdout: String,
    pub stderr: String,
    /// The status of the web answer (http, elasticsearch, rabbitmq), for the log.
    pub http_status: Option<u16>,
    pub timed_out: bool,
    /// A reader stopped at the read limit.
    pub truncated: bool,
    /// The output ended before the service finished it.
    pub cut_off: bool,
    /// stderr is a text of the kind itself, whole.
    pub own_stderr: bool,
}

impl fmt::Debug for Performed {
    // The output of a service can hold a secret: its size only.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Performed")
            .field("exit_code", &self.exit_code)
            .field("stdout", &self.stdout.len())
            .field("stderr", &self.stderr.len())
            .field("timed_out", &self.timed_out)
            .field("truncated", &self.truncated)
            .field("cut_off", &self.cut_off)
            .field("own_stderr", &self.own_stderr)
            .field("http_status", &self.http_status)
            .finish()
    }
}

/// The one process of a call of a kind that is not brokered (`command`). The core runs it with `exec::run`.
#[derive(Default)]
pub struct Spawn {
    pub program: String,
    pub args: Vec<String>,
    /// The whole environment of the program.
    pub env: Env,
    pub cwd: Option<String>,
    /// What goes to its standard input.
    pub input: Option<Vec<u8>>,
}

impl fmt::Debug for Spawn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Spawn")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("env", &self.env)
            .field("cwd", &self.cwd)
            .field("input", &self.input.as_ref().map(Vec::len))
            .finish()
    }
}

/// What `open` gives back, and what the core keeps while the target is open. It is never written anywhere.
#[derive(Clone, Default)]
pub struct Opened {
    /// The inventory target, or the one that the kind filled in its place (kafka: the path of the private file of its
    /// client configuration). A kind that fills none leaves it empty, and the core puts the inventory target there.
    pub target: Object,
    /// The `extras` of the JavaScript that are plain values.
    pub extras: Object,
    /// The `extras` that are live things, such as a connection or a child process.
    pub held: Option<Arc<dyn Any + Send + Sync>>,
    /// Replaces the UP line with a WARN line.
    pub warn: Option<String>,
    /// A WARN line each, after it.
    pub notes: Vec<String>,
    /// The names of saved passwords that the login did not need.
    pub unused_secrets: Vec<String>,
    /// The tunnel of the target, set by the core.
    pub tunnel: Option<Arc<dyn Tunnel>>,
}

impl fmt::Debug for Opened {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Opened")
            .field("target", &"***")
            .field("extras", &"***")
            .field("warn", &self.warn)
            .field("notes", &self.notes)
            .field("unused_secrets", &self.unused_secrets)
            .finish_non_exhaustive()
    }
}

/// An `open` that failed: the text of the SKIPPED line.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct OpenFailed {
    pub error: String,
    /// The name of a saved password that the server got and may have refused.
    pub gave_secret: Option<String>,
    /// A stop ended the open: nothing is said of the target.
    pub late: bool,
}

impl From<String> for OpenFailed {
    fn from(error: String) -> Self {
        OpenFailed {
            error,
            gave_secret: None,
            late: false,
        }
    }
}

/// Shows an address at a reconnect; false when it could not be sent.
pub type ShowAddress = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// What a browser login needs (`ctx.login`); only the mcp kind reads it.
#[derive(Clone)]
pub struct LoginCtx {
    pub label: Option<String>,
    pub project: Option<String>,
    pub browser: bool,
    /// The terminal of the run.
    pub terminal: Arc<dyn OwnerTerminal>,
    pub open_browser: Option<Hook>,
    /// At a reconnect: gives the address to `ksproxy reconnect`; false when it could not be sent.
    pub show_address: Option<ShowAddress>,
    /// The store of the run, where the login keeps its tokens. At a reconnect `start` gives one of its own around it, as
    /// `storeOfReconnect` of src/start.js: it is told before each use that may unlock the store (so that the command is
    /// told to wait for the passphrase), and the text of a store with no terminal to ask at says what to do.
    pub store: Arc<dyn Store>,
}

/// The context of `open`, in `start`, `reconnect` and `doctor`.
pub struct OpenCtx<'a> {
    pub env: &'a Env,
    pub session_dir: &'a str,
    pub secret_files: &'a [String],
    /// Set when `secret_files` is not complete: a kind that uses it must fail with this text.
    pub secret_files_problem: Option<&'a str>,
    /// What `prepare` made for this target.
    pub prepared: Option<&'a Value>,
    /// The values of the variables and files that `secrets` named.
    pub secrets: &'a Env,
    pub stop: Stop,
    pub say: Say,
    /// Shared: a kind that closes a connection later keeps it in `held`.
    pub ssh: Arc<dyn SshConnections>,
    /// Shared: what reads the lines of a program later keeps it for `hide`.
    pub files: Arc<dyn SecretFiles>,
    pub tunnel: Option<Arc<dyn Tunnel>>,
    pub login: Option<LoginCtx>,
    /// `ctx.onRefused`: the server refused the credential after the target opened.
    pub on_refused: Option<Hook>,
    /// The helper of the saved ssh passwords, when a login of the run has one.
    pub askpass: Option<&'a dyn Askpass>,
    /// At a reconnect: why each name of `optional_at_reconnect` was not given.
    pub missing_secrets: Option<&'a BTreeMap<String, String>>,
    pub reconnect: bool,
    /// The file of the extra CAs of the machine, when there is one (postgres, mysql).
    pub extra_ca_bundle: Option<&'a str>,
    /// `start -v` (mcp).
    pub verbose: bool,
    /// The full screen of `start` is shown (kubernetes).
    pub in_screen: bool,
    /// `ksproxy doctor`: a kind may leave to its check what open would run, as the command kind its ping.
    pub checking: bool,
}

impl fmt::Debug for OpenCtx<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenCtx")
            .field("env", &"***")
            .field("session_dir", &self.session_dir)
            .field("secrets", &"***")
            .field("reconnect", &self.reconnect)
            .finish_non_exhaustive()
    }
}

/// The context of `perform`.
pub struct CallCtx<'a> {
    pub env: &'a Env,
    pub secrets: &'a Env,
    pub time_limit: Duration,
    /// The read limit of each stream.
    pub max_bytes: usize,
    pub stop: Stop,
    /// The call as `decide` got it.
    pub input: &'a Value,
    pub opened: &'a Opened,
}

impl fmt::Debug for CallCtx<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CallCtx")
            .field("env", &"***")
            .field("secrets", &"***")
            .field("time_limit", &self.time_limit)
            .field("max_bytes", &self.max_bytes)
            .finish_non_exhaustive()
    }
}

/// The context of `probe` and of the doctor check.
pub struct CheckCtx<'a> {
    pub env: &'a Env,
    pub secrets: &'a Env,
    pub time_limit: Duration,
    pub stop: Stop,
    pub opened: &'a Opened,
    /// As in `OpenCtx`.
    pub extra_ca_bundle: Option<&'a str>,
}

/// The answer of the doctor check.
#[derive(Debug, PartialEq, Eq)]
pub struct Checkup {
    pub ok: bool,
    pub detail: String,
    /// What the owner can do, said as a line of its own (postgres, mysql).
    pub way_out: Option<String>,
}

/// The context of `validate`.
pub struct ValidateCtx<'a> {
    pub reviewers: &'a Object,
    /// The ports that the entries before this one name, of every kind.
    pub seen_ports: &'a mut BTreeSet<u16>,
}

/// The context of `record`.
pub struct RecordCtx<'a> {
    pub env: &'a Env,
    /// Every selected target of this kind, the skipped ones too.
    pub selected: &'a [Object],
    pub secret_files: &'a [String],
    pub reviewed: bool,
}

/// The context of `command`.
pub struct CommandCtx<'a> {
    pub dir: &'a str,
    pub env: &'a Env,
    pub session: &'a Object,
    pub input: &'a Value,
}

/// The context of `for_check`, the part of `ksproxy check` that `open` does for a target.
pub struct ForCheckCtx<'a> {
    pub env: &'a Env,
    pub secret_files: &'a [String],
    pub secret_files_problem: Option<&'a str>,
    /// `{ host, jumps, identityFile?, options? }` of the tunnel of the target.
    pub route: Option<&'a Object>,
}

/// What `secrets(target)` names.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Secrets {
    pub env: Vec<String>,
    pub files: Vec<String>,
    /// The names of `env` that hold only a user name.
    pub users: Vec<String>,
    pub optional_at_reconnect: Vec<String>,
}

/// A file that the kind writes into the session folder.
#[derive(Debug)]
pub struct SessionFile {
    pub name: String,
    pub text: String,
}

/// The `close` of a kind: the time limit and the name under which a test may change it.
#[derive(Debug)]
pub struct CloseLimit {
    pub name: &'static str,
    pub limit: Duration,
}

/// How a brokered kind reaches a service through a tunnel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunnelWay {
    /// The kind refuses the field `tunnel`.
    None,
    /// The kind makes the connections itself over ssh streams (`tunnelTo`).
    Streams,
    /// The client is a program: the core opens a loopback listener (`tunnelListener`).
    Listener,
    /// The client runs on the last server (`tunnelRuns`).
    Runs,
}

/// How the health loop asks `probe` of a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeEvery {
    /// In the round of all targets: a kind without `probeEvery`.
    Round,
    /// Not at all: a kind with `probeEvery` that gives none for this target has nothing to probe.
    Never,
    /// On a timer of its own, every so many seconds.
    Seconds(u64),
}

/// A kind of target: each field of docs/KINDS.md. A function with a body is optional there; the body does what the core
/// does without it.
pub trait Kind: Send + Sync {
    // Names and the tool.

    fn names(&self) -> &'static Names;

    fn tool(&self) -> &'static Tool;

    /// `baseOf`: the key of the kind whose fields and formats this kind has; another than its own for a kind that the
    /// owner defines in the inventory.
    fn base_key(&self) -> &'static str {
        self.names().key
    }

    /// `ownKind` of src/kinds/own.js, which the command kind alone gives: a kind of the owner under `name`, from a
    /// definition of `kinds` that was checked, or an empty one (a session file holds no program).
    fn own_kind(
        &self,
        name: &str,
        label: Option<&str>,
        description: Option<&str>,
        definition: &Object,
    ) -> Option<Arc<dyn Kind>> {
        let _ = (name, label, description, definition);
        None
    }

    /// The description that the owner wrote for a kind of its own.
    fn own_description(&self) -> Option<&str> {
        None
    }

    /// `tool.definition`: the entry of `tools/list`.
    fn definition(&self) -> Value;

    /// False: the tool is never in `tools/list`.
    fn listed(&self) -> bool {
        true
    }

    /// The line for the tool in `AGENT.md`; it holds the tool name.
    fn tool_bullet(&self) -> &'static str;

    /// What the audit entry keeps of a call that is an object; None for every other kind.
    fn audited_detail(&self, call: &Value) -> Option<Value> {
        let _ = call;
        None
    }

    /// The text of a call in a log line, for a kind whose call is an object, from what the audit entry keeps of it; it
    /// takes any value, since the log can be edited. None for every other kind.
    fn detail_text(&self, recorded: &Object) -> Option<String> {
        let _ = recorded;
        None
    }

    // Inventory and selection.

    /// The entries that `ksproxy init` writes.
    fn sample(&self) -> Vec<Object>;

    /// The entries that `ksproxy init` writes in place of `sample`, with ports that are not in `taken`.
    fn free_sample(&self, taken: &BTreeSet<u16>) -> Option<Vec<Object>> {
        let _ = taken;
        None
    }

    /// The ports on this machine that the entries listen on; None for a kind without ports. The entries of another file
    /// are not checked.
    fn ports(&self, entries: &[Object]) -> Option<Vec<i64>> {
        let _ = entries;
        None
    }

    /// The validated target, which carries `kind`. Its error starts with `place`.
    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object>;

    /// The files that hold credentials, of the entries of every inventory file.
    fn secret_files(&self, entries: &[Object]) -> Vec<String> {
        let _ = entries;
        Vec::new()
    }

    // A session.

    /// Cleans up what a killed run left; the lines to print.
    fn reap_stale<'a>(&'a self, socket_dir: &'a str, env: &'a Env) -> Boxed<'a, Vec<String>> {
        let _ = (socket_dir, env);
        Box::pin(async { Vec::new() })
    }

    /// Data for `open`, by target name.
    fn prepare(&self, targets: &[Object], env: &Env) -> Result<BTreeMap<String, Value>, String> {
        let _ = (targets, env);
        Ok(BTreeMap::new())
    }

    /// Where the target leads, for the OPENING entry of the log. `extra_ca_bundle`: as `OpenCtx` has it.
    fn opening_message(&self, target: &Object, extra_ca_bundle: Option<&str>) -> String;

    /// `{ name, host, options, passwordEnv }` of a login with a saved password.
    fn password_way(&self, target: &Object) -> Option<Object> {
        let _ = target;
        None
    }

    /// The open may start an ssh that asks on the terminal.
    fn ssh_may_ask(&self, target: &Object) -> bool {
        let _ = target;
        false
    }

    /// What the target allows, for its UP line, in place of the count of its rules.
    fn count(&self, target: &Object, opened: &Opened, entries: Option<&[&Opened]>) -> Option<String> {
        let _ = (target, opened, entries);
        None
    }

    /// Always awaited to its end, never raced against `ctx.stop`: dropping a future ends its work half way. State that
    /// changes later has a lock in `held`: `perform`, `probe`, `hidden_now` and `close` run at the same time on one
    /// `Opened`. No lock is held over an await.
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>>;

    /// None: the kind holds nothing open.
    fn close_limit(&self) -> Option<CloseLimit> {
        None
    }

    fn close<'a>(&'a self, opened: &'a Opened, env: &'a Env) -> Boxed<'a, ()> {
        let _ = (opened, env);
        Box::pin(async {})
    }

    /// `close` passed its limit.
    fn on_close_timeout(&self, opened: &Opened) {
        let _ = opened;
    }

    /// The target as written to `session.json`: `kind`, `name`, `description`, `allow` and `state` at least.
    /// The record is a copy: where `session_files` shortens what it holds (mcp), the core calls `session_files` first and
    /// then `record` again, at every write.
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object;

    fn session_files(&self, opened: &[&Opened], env: &Env) -> Vec<SessionFile> {
        let _ = (opened, env);
        Vec::new()
    }

    /// The text of the UP line when the target is back, where it is not `back_message`.
    fn up_message(&self, opened: &Opened) -> Option<String> {
        let _ = opened;
        None
    }

    /// `probeEvery`: how the health loop asks `probe` of an opened target.
    fn probe_every(&self, opened: &Opened) -> ProbeEvery {
        let _ = opened;
        ProbeEvery::Round
    }

    /// "up" or any other word. Not asked of a brokered kind.
    fn state<'a>(&'a self, session_target: &'a Object, env: &'a Env) -> Boxed<'a, String> {
        let _ = (session_target, env);
        Box::pin(async { "up".to_owned() })
    }

    /// The text of the DOWN line.
    fn down_message(&self, session_target: &Object, state: &str, opened: &Opened) -> String;

    /// The text of the UP line when the target is back.
    fn back_message(&self) -> &'static str;

    /// The one fixed, read-only check of `ksproxy doctor`, on the inventory target (`ctx.opened.target`). The trial
    /// through a tunnel calls it before `open`: `extras` and `held` are empty then.
    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        let _ = ctx;
        Box::pin(async {
            Checkup {
                ok: true,
                detail: "opened".to_owned(),
                way_out: None,
            }
        })
    }

    // A call.

    /// The order of the checks in here is the behaviour. It may take long (`regex(...)` rules): async code calls it off
    /// the threads of the runtime.
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided;

    /// The one process of a call; a brokered kind has `perform` instead.
    fn command(&self, session_target: &Object, decided: &Decided, ctx: &CommandCtx<'_>) -> Result<Spawn, String> {
        let _ = (session_target, decided, ctx);
        Err("this kind starts no program for a call".to_owned())
    }

    /// Why the words of a refused call are not sent to the reviewer.
    fn words_not_for_review(&self, argv: &[String]) -> Option<String> {
        let _ = argv;
        None
    }

    fn not_for_review(&self, argv: &[String]) -> Option<String> {
        let _ = argv;
        None
    }

    /// False: the review service refuses on what it knows itself.
    fn review_server_check(&self, entry: &Object, subject: &Object) -> bool {
        let _ = (entry, subject);
        true
    }

    /// Folders to hide in output, each with its label.
    fn scrub_dirs(&self, session_targets: &[Object]) -> Vec<(String, String)> {
        let _ = session_targets;
        Vec::new()
    }

    fn scrub_text(&self, text: String, session_targets: &[Object]) -> String {
        let _ = session_targets;
        text
    }

    /// The target as `decide` needs it in `ksproxy check`; an error is the text of `DENIED:`.
    fn for_check(&self, target: &Object, ctx: &ForCheckCtx<'_>) -> Result<Object, String> {
        let _ = ctx;
        Ok(target.clone())
    }

    /// More lines of `ksproxy check` for an allowed call.
    fn check_extra(&self, target: &Object, decided: &Decided) -> Vec<String> {
        let _ = (target, decided);
        Vec::new()
    }

    /// The call as the tool would get it, from the words of `ksproxy check`.
    fn check_input(&self, words: &[String]) -> Value {
        if self.tool().detail == Detail::Words {
            words.into()
        } else {
            words.join(" ").into()
        }
    }

    /// The warnings of `start` and `check`; None: those of the allow list (`allowlist::allow_warnings`).
    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        let _ = target;
        None
    }

    /// The kind can show where the words of a call are (`wordPlaces`).
    fn has_word_places(&self) -> bool {
        false
    }

    fn word_places(&self, input: &Value) -> Option<Places> {
        let _ = input;
        None
    }

    // Notes.

    /// The section of `AGENT.md` for a target of the session.
    fn agent_section(&self, session_target: &Object) -> String;

    /// Fields that are added to the target in `list_targets`.
    fn list_fields(&self, session_target: &Object) -> Object {
        let _ = session_target;
        Object::new()
    }

    /// How to narrow a call whose output was cut.
    fn cut_hint(&self) -> Option<&'static str> {
        None
    }

    // Brokered kinds.

    /// Carried out inside `ksproxy start`: `perform`, and no `command` and no `state`.
    fn brokered(&self) -> bool {
        false
    }

    /// `target` is the record, not the inventory target; the address and the like are in `ctx.opened.target`. An error is
    /// never shown: the agent and the log get the fixed text of a call that failed. What the agent may read goes into
    /// `Performed.stderr`.
    fn perform<'a>(
        &'a self,
        target: &'a Object,
        decided: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        let _ = (target, decided, ctx);
        Box::pin(async { Err("this kind carries out no call".to_owned()) })
    }

    fn secrets(&self, target: &Object) -> Secrets {
        let _ = target;
        Secrets::default()
    }

    /// The state for the health loop, of the record; None: the recorded state.
    fn probe<'a>(&'a self, target: &'a Object, ctx: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        let _ = (target, ctx);
        Box::pin(async { None })
    }

    /// The fixed reason of a credential that the server refused after the open.
    fn refused_reason(&self, opened: &Opened) -> Option<&'static str> {
        let _ = opened;
        None
    }

    /// Texts that the kind holds now and that are hidden as the secrets are.
    fn hidden_now(&self, opened: &Opened) -> Vec<String> {
        let _ = opened;
        Vec::new()
    }

    /// The forms of the secrets that are sent or shown and are no secret value as it is.
    fn hidden_forms(&self, target: &Object, secrets: &Env) -> Vec<String> {
        let _ = (target, secrets);
        Vec::new()
    }

    /// The names of variables of `secrets` whose values are not hidden.
    fn shown_secrets(&self, target: &Object) -> Vec<String> {
        let _ = target;
        Vec::new()
    }

    /// Why the values of the secrets cannot be used (`valueProblem`), before anything is opened.
    fn value_problem(&self, target: &Object, secrets: &Env, tunnelled: bool) -> Option<String> {
        let _ = (target, secrets, tunnelled);
        None
    }

    // Tunnels.

    fn tunnel_way(&self) -> TunnelWay {
        TunnelWay::None
    }

    /// The address of the service, `host:port`, that the last server connects to; an error holds no secret.
    fn tunnel_to(&self, target: &Object, secrets: &Env) -> Result<String, String> {
        let _ = (target, secrets);
        Err("the address of the service could not be found".to_owned())
    }

    /// An inventory error of a target with `tunnel`, known without a secret.
    fn tunnel_problem(&self, target: &Object) -> Option<String> {
        let _ = target;
        None
    }
}

/// The list of kinds, in the order of src/kinds/index.js. Every function that reads `KINDS` there takes it; `ksp_kinds::all()` makes it.
#[derive(Clone)]
pub struct Kinds(pub Vec<Arc<dyn Kind>>);

impl Kinds {
    pub fn iter(&self) -> impl Iterator<Item = &dyn Kind> {
        self.0.iter().map(|kind| &**kind)
    }

    /// The kind of a key, to take into a task that is spawned (`perform`, `close`).
    pub fn shared(&self, key: &str) -> Option<Arc<dyn Kind>> {
        self.0.iter().find(|kind| kind.names().key == key).cloned()
    }

    /// These kinds, then the own kinds of an inventory or a session.
    pub fn with_own(&self, own: &[Arc<dyn Kind>]) -> Kinds {
        Kinds(self.0.iter().chain(own).cloned().collect())
    }

    pub fn by_key(&self, key: &str) -> Option<&dyn Kind> {
        self.iter().find(|kind| kind.names().key == key)
    }

    /// A kind without a flag is never found by its flag.
    pub fn by_flag(&self, flag: &str) -> Option<&dyn Kind> {
        self.iter().find(|kind| kind.names().flag == Some(flag))
    }

    pub fn by_tool(&self, name: &str) -> Option<&dyn Kind> {
        self.iter().find(|kind| kind.tool().name == name)
    }

    /// The kinds that have a flag for `ksproxy start`.
    pub fn flagged(&self) -> impl Iterator<Item = &dyn Kind> {
        self.iter().filter(|kind| kind.names().flag.is_some())
    }

    pub fn by_cli_name(&self, name: &str) -> Option<&dyn Kind> {
        self.iter().find(|kind| cli_name(*kind) == name)
    }

    /// The files that hold credentials, over every kind and every entry of the inventory (an object by kind key).
    pub fn secret_files_of(&self, inventory: &Object) -> Vec<String> {
        let entries = |kind: &dyn Kind| {
            let list = inventory.get(kind.names().key).and_then(Value::as_array);
            list.into_iter()
                .flatten()
                .filter_map(|entry| entry.as_object().cloned())
                .collect::<Vec<_>>()
        };
        self.iter().flat_map(|kind| kind.secret_files(&entries(kind))).collect()
    }
}

/// The name of a kind on the command line: its flag, or its key.
pub fn cli_name(kind: &dyn Kind) -> &'static str {
    kind.names().flag.unwrap_or(kind.names().key)
}

/// What a target allows, for its UP line: the count of its kind, else the count of its rules. So it is too when the
/// count of the kind panics, where `countOf` of Node catches a throw.
pub fn count_of(kind: &dyn Kind, target: &Object, opened: &Opened, entries: Option<&[&Opened]>) -> String {
    let own = catch_unwind(AssertUnwindSafe(|| kind.count(target, opened, entries)));
    if let Some(own) = own.ok().flatten().filter(|own| !own.is_empty()) {
        return own;
    }
    let rules = target.get("allow").and_then(Value::as_array);
    count_rules(rules.map(Vec::len))
}

/// The shared ssh connections (`openMaster`, `closeMaster`, `checkMaster` of src/kinds/ssh/master.js): written by the
/// part ssh, used by kubernetes. A kind with a tunnel takes `ctx.tunnel` in its place.
pub trait SshConnections: Send + Sync {
    fn open_master<'a>(&'a self, open: MasterOpen<'a>, env: &'a Env) -> Boxed<'a, Result<Master, OpenFailed>>;
    fn close_master<'a>(&'a self, socket: &'a str, host: &'a str, pid: Option<i32>, env: &'a Env) -> Boxed<'a, ()>;
    /// Whether the connection still answers.
    fn check_master<'a>(&'a self, socket: &'a str, host: &'a str, env: &'a Env) -> Boxed<'a, bool>;
}

/// Takes a text and gives it with each path of a private file hidden (`privateFiles.hide`).
pub type Hide = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// What `open_master` opens.
pub struct MasterOpen<'a> {
    pub socket: &'a str,
    pub host: &'a str,
    /// More words of ssh, such as `-L`.
    pub extra: &'a [String],
    pub identity_file: Option<&'a str>,
    pub options: &'a [String],
    pub stop: Option<Stop>,
    /// ssh may ask no question (a reconnect).
    pub batch: bool,
    /// A login with a saved password, through the helper (`savedPasswordLogin`).
    pub login: Option<PasswordLogin<'a>>,
    /// `privateFiles.hide`: for each text that may hold the path of a private key.
    /// What reads the lines of ssh lives as long as the connection and calls it for every line.
    pub hide: Hide,
}

impl fmt::Debug for MasterOpen<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MasterOpen")
            .field("socket", &self.socket)
            .field("host", &self.host)
            .field("batch", &self.batch)
            .field("login", &self.login.as_ref().map(|_| "***"))
            .finish_non_exhaustive()
    }
}

/// The saved password of one login.
pub struct PasswordLogin<'a> {
    pub askpass: &'a dyn Askpass,
    /// `{ name, host, options, passwordEnv }`.
    pub way: &'a Object,
    pub value: &'a str,
    /// The other questions of ssh cannot be asked.
    pub reconnect: bool,
}

impl fmt::Debug for PasswordLogin<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PasswordLogin(***)")
    }
}

/// A shared connection that opened.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Master {
    /// For `close_master`; None when ssh does not say it.
    pub pid: Option<i32>,
    /// The names of saved passwords that the login did not need.
    pub unused_secrets: Vec<String>,
}

/// The store of remembered secrets and browser logins (`vaultAccess` of src/vault-access.js): written by the part
/// secrets (`VaultAccess`), used by start, mcpkind and secrets. `start` puts its own around it for a reconnect
/// (`storeOfReconnect`), which is told of each use before it happens.
///
/// `kind` is `secret` or `login`. Each function may unlock the store first, which can run a keychain program or ask for
/// the passphrase in a turn of the terminal: never call one while a turn is held, it would wait for itself. A future that
/// is dropped at a question gives the terminal back and keeps nothing. An error is a finished text, which holds no value
/// and no path.
pub trait Store: Send + Sync {
    /// The remembered thing of this name. It never makes the store.
    fn read<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, StoreRead>;

    /// Writes a thing in place of the one of the same kind and name, and makes the store when there is none.
    fn write<'a>(&'a self, kind: &'a str, name: &'a str, value: &'a Value) -> Boxed<'a, Result<(), String>>;

    /// The file of a thing, whether it is there or not. It makes the store when there is none.
    fn item_path<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, Result<String, String>>;
}

/// What `Store::read` found. `Debug` hides the value.
#[derive(Clone, PartialEq)]
pub enum StoreRead {
    Missing,
    Value {
        /// A text for a secret, an object for a login; the store can hold any JSON.
        value: Value,
        /// When it was written, as `toISOString` gives it.
        written: String,
    },
    Failed {
        error: String,
        /// A damaged login, which the next login replaces: it tells it from an error of the store.
        damaged: bool,
    },
}

impl std::fmt::Debug for StoreRead {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreRead::Missing => f.write_str("Missing"),
            StoreRead::Value { written, .. } => write!(f, "Value(***, {written})"),
            StoreRead::Failed { error, damaged } => write!(f, "Failed({error}, damaged {damaged})"),
        }
    }
}

/// The private files of a session, of a secret that is a whole file (`secretFiles` of src/secret-file.js): written by the
/// part secrets. What a word of a command may not reach is `file_limits`, not this.
pub trait SecretFiles: Send + Sync {
    /// Writes the file of a key of a target and gives its path; a kubeconfig is checked with kubectl first.
    fn place<'a>(&'a self, file: PlaceFile<'a>) -> Boxed<'a, Result<String, String>>;
    /// The text with `[secret NAME]` in place of each private path that this object made.
    fn hide(&self, text: &str) -> String;
    /// `removeTarget`: removes each private file of a target, once it is closed or did not open; false when one stayed.
    fn remove_target(&self, target: &str) -> bool;
    /// The paths that this object made.
    fn paths(&self) -> Vec<String>;
}

/// `fetchPrivate` of src/secret-file.js: the path of a private file for a connection that start does not open as a
/// target, whose secrets were not looked up. A `value` that is an absolute path is that file. For a reference, `lookup`
/// gives its value first (or why it has none), and nothing is written once `stop` is set.
pub async fn fetch_private<Found: Future<Output = Result<String, String>>>(
    files: Option<&dyn SecretFiles>,
    target: &str,
    key: &str,
    value: &str,
    lookup: Option<impl FnOnce(String) -> Found>,
    stop: Option<Stop>,
) -> Result<String, String> {
    if !is_secret_ref(&value.into()) {
        return Ok(value.to_owned());
    }
    let (Some(files), Some(lookup)) = (files, lookup) else {
        let label = secret_name_of(value).unwrap_or(value);
        return Err(format!("{label} was not looked up for this connection"));
    };
    let found = lookup(value.to_owned()).await?;
    if stop.as_ref().is_some_and(|stop| *stop.borrow()) {
        return Err("stopped".to_owned());
    }
    let secrets = Env::from([(value.to_owned(), found)]);
    files
        .place(PlaceFile {
            target,
            key,
            value,
            secrets: &secrets,
            stop,
        })
        .await
}

/// What `place` writes.
#[derive(Debug)]
pub struct PlaceFile<'a> {
    /// The name of the target.
    pub target: &'a str,
    /// "kubeconfig", "identityFile", "clientConfig" or "tunnel.identityFile".
    pub key: &'a str,
    /// The reference of the source, not the value.
    pub value: &'a str,
    pub secrets: &'a Env,
    pub stop: Option<Stop>,
}

/// The way from `ksproxy mcp` to the running session (`askCall` of src/broker.js, `askReview` of src/review.js):
/// written by the part wire, used by the part agent. Neither fails: what went wrong is the answer.
pub trait SessionLink: Send + Sync {
    /// **Always await it to its end:** never race it, never drop it. A call that is dropped before its GO is run by nobody
    /// and written in no log. To end the wait, use `CallOptions::leave`.
    fn call<'a>(
        &'a self,
        socket: &'a str,
        request: &'a Value,
        wait: Duration,
        options: CallOptions<'a>,
    ) -> Boxed<'a, CallAnswer>;

    /// Asks the reviewer; `wait` is `REVIEW_WAIT` where the caller has no other. `leave` ends it as that of a call,
    /// without an approval.
    fn review<'a>(
        &'a self,
        socket: &'a str,
        subject: &'a Value,
        wait: Duration,
        leave: Option<Stop>,
    ) -> Boxed<'a, Reviewed>;
}

/// How long a review is waited for.
pub const REVIEW_WAIT: Duration = Duration::from_millis(70_000);

/// What a review gave. Only `Approved` lets a call run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reviewed {
    Approved {
        certainty: Certainty,
        reason: String,
    },
    /// Refused, or no review could be had.
    Not {
        short: String,
    },
}

/// How sure the reviewer is of an approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Certainty {
    Sure,
    Likely,
}

impl Certainty {
    /// The word of the JavaScript, as the log records it.
    pub fn as_str(self) -> &'static str {
        match self {
            Certainty::Sure => "sure",
            Certainty::Likely => "likely",
        }
    }
}

/// The options of one call.
#[derive(Debug, Default)]
pub struct CallOptions<'a> {
    /// The word of the kind, for a refusal; None for a request that names no target.
    pub word: Option<&'a str>,
    /// The session acknowledges a call (`session.json` says `callGo`).
    pub acks: bool,
    /// Of a caller that is about to end: it ends the wait at once, as a session that does not answer. True already:
    /// nothing is sent. Wait for it with `stopped`: a sender that is gone is no stop.
    pub leave: Option<Stop>,
}

/// The terminal of the owner (`makeTerminal` of src/terminal.js): written by the part secrets, used by ssh, mcpkind,
/// secrets and start. Every question is asked in a `Turn`; `exclusive(fn, { line: true })` of the opening line is the
/// supertrait `opening_line::Exclusive`.
pub trait OwnerTerminal: Exclusive {
    /// Whether it can ask: it is a terminal.
    fn can_ask(&self) -> bool;

    /// `terminal.exclusive`: waits for its turn, one at a time and in the order of the calls. The turn ends when it is
    /// dropped. `hidden`: a block of hidden questions, which owns raw mode from its first question to its end, so that
    /// nothing typed between two questions is echoed.
    fn exclusive(&self, hidden: bool) -> Boxed<'_, Box<dyn Turn + '_>>;

    /// `terminal.exclusive(() => terminal.ask(prompt, { stop }))`: one hidden question.
    fn ask_alone<'a>(&'a self, prompt: &'a str, stop: Stop) -> Boxed<'a, Typed> {
        Box::pin(async move { self.exclusive(false).await.ask(prompt, Some(stop)).await })
    }

    /// A line on the terminal, outside a turn.
    fn note(&self, text: &str);

    /// `ctrlCCancels`: runs `work`, and while it runs a question that it asks ends as cancelled at Ctrl-C, without
    /// SIGINT, and when `stop` turns true. It counts only for what `work` itself asks, not for a task that it spawns.
    /// `before_block` is called once before each block of hidden questions of `work` takes the input.
    fn ctrl_c_cancels<'a>(
        &'a self,
        stop: Option<Stop>,
        before_block: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()>;

    /// Ends a question in progress; from then on a question writes no prompt and gives `Cancelled`.
    fn stop(&self);

    /// Whether `stop` was called.
    fn stopped(&self) -> bool;
}

/// One turn at the terminal. Its end is its drop: raw mode goes off then.
pub trait Turn: Send {
    /// A hidden question. `stop` ends it as cancelled.
    fn ask<'a>(&'a mut self, prompt: &'a str, stop: Option<Stop>) -> Boxed<'a, Typed>;

    /// A line on the terminal; nothing once the block was ended by a stop.
    fn note(&mut self, text: &str);

    /// A stop (of the terminal or of `ctrl_c_cancels`) ended the block: `exclusive` of the JavaScript throws
    /// `QUESTIONS_STOPPED` then.
    fn ended(&self) -> bool;
}

/// The text of the error of a block of questions that a stop ended.
pub const QUESTIONS_STOPPED: &str = "the questions were stopped";

/// What was typed at a question. The text can be a password: `Debug` hides it.
#[derive(Clone, PartialEq, Eq)]
pub enum Typed {
    Text(String),
    /// Ctrl-C, the end of input or a stop.
    Cancelled,
    /// Past the limit of the value.
    TooLong,
}

impl fmt::Debug for Typed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Typed::Text(_) => f.write_str("Text(***)"),
            Typed::Cancelled => f.write_str("Cancelled"),
            Typed::TooLong => f.write_str("TooLong"),
        }
    }
}

/// The helper of the saved ssh passwords (`ctx.askpass`): `askpassServer` of src/kinds/ssh/askpass.js and `loginMemory`
/// of src/start.js. `way` is `{ name, host, options, passwordEnv }`.
pub trait Askpass: Send + Sync {
    /// One login. `ask_owner`: the other questions of ssh go to the terminal; false at a reconnect.
    fn login(&self, target: &str, name: &str, value: &str, ask_owner: bool) -> Result<Box<dyn AskLogin>, String>;
    /// Why a target with a saved password is not tried.
    fn problem(&self, way: &Object, reconnect: bool) -> Option<String>;
    fn worked(&self, way: &Object);
    fn failed(&self, way: &Object);
}

/// The login of one ssh.
pub trait AskLogin: Send + Sync {
    /// The name of the secret.
    fn name(&self) -> &str;
    /// The program file of the helper.
    fn program(&self) -> &str;
    /// The environment of the one ssh.
    fn env(&self) -> &Env;
    fn started(&self, pid: u32);
    /// Turns true when the login ends the ssh.
    fn stop(&self) -> Stop;
    fn result(&self) -> AskResult;
    /// A question waits for its answer, as one in the terminal.
    fn question_open(&self) -> bool;
    fn end(&self);
}

/// What a login did: whether the password was asked and given, and why it failed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct AskResult {
    pub asked: bool,
    pub given: bool,
    pub error: Option<String>,
}

/// The tunnel of an open target (`ctx.tunnel`, `opened.tunnel`). Each way of `TunnelWay` has its own functions.
pub trait Tunnel: Send + Sync {
    /// Listener: the loopback host and port, and the name of the port forward when one is used.
    fn address(&self) -> Option<(String, u16, Option<String>)> {
        None
    }

    /// Listener: the listener accepts while the guard lives.
    fn hold(&self) -> Option<Box<dyn Any + Send>> {
        None
    }

    /// Streams: one new stream to the service.
    fn connect(&self) -> Boxed<'_, Result<Box<dyn Duplex>, String>> {
        Box::pin(async { Err("this tunnel gives no streams".to_owned()) })
    }

    /// Runs: `words` on the last server, with `input` on its standard input. `kill_at_limit` as
    /// `command::Client::kill_at_limit`.
    fn run<'a>(
        &'a self,
        words: &'a [String],
        input: &'a [u8],
        time_limit: Duration,
        max_bytes: usize,
        stop: Stop,
        kill_at_limit: bool,
    ) -> Boxed<'a, Result<Performed, String>> {
        let _ = (words, input, time_limit, max_bytes, stop, kill_at_limit);
        Box::pin(async { Err("this tunnel runs no client".to_owned()) })
    }
}

/// A stream both ways: a socket, or a stream over a shared ssh connection.
pub trait Duplex: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Duplex for T {}

/// A stream of a route to a service: over ssh, or through a cluster.
pub trait RouteStream: Duplex {
    /// What stays with its owner when the stream is given away, as to the listener of start.
    fn handle(&self) -> Arc<dyn StreamEnd>;
}

/// What its owner keeps of a stream that it gave away.
pub trait StreamEnd: Send + Sync {
    /// Ends the stream and what is behind it, at once.
    fn destroy(&self);

    /// Once what is behind it is gone (the program, the connection): the fixed reason of a failure, None when it ended
    /// well.
    fn exited(&self) -> Boxed<'_, Option<String>>;

    /// Gone, and its user is done with it.
    fn closed(&self) -> Boxed<'_, ()>;

    /// Closed by a failure or by `destroy`; never after a whole end.
    fn broken(&self) -> Boxed<'_, ()>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stand_ins::{EchoKind, StandInFiles, kinds};
    use serde_json::json;

    fn object(value: Value) -> Object {
        value.as_object().cloned().unwrap_or_default()
    }

    struct NoAskpass;

    impl Askpass for NoAskpass {
        fn login(&self, _: &str, _: &str, _: &str, _: bool) -> Result<Box<dyn AskLogin>, String> {
            Err("none".into())
        }
        fn problem(&self, _: &Object, _: bool) -> Option<String> {
            None
        }
        fn worked(&self, _: &Object) {}
        fn failed(&self, _: &Object) {}
    }

    #[test]
    fn a_pipe_is_a_duplex() {
        let (one, _other) = tokio::io::duplex(8);
        let _boxed: Box<dyn Duplex> = Box::new(one);
    }

    // test/kinds-contract.test.js with test/fixtures/kind-echo.js: the list and what the core does without a field
    #[test]
    fn a_kind_is_found_and_counted() {
        let list = Kinds(vec![Arc::new(EchoKind)]);
        for found in [
            list.by_key("echo"),
            list.by_flag("echo"),
            list.by_tool("echo_exec"),
            list.by_cli_name("echo"),
        ] {
            assert_eq!(found.map(|kind| kind.names().key), Some("echo"));
        }
        assert_eq!(kinds().by_flag("kube").map(|kind| kind.names().key), Some("kubernetes"));
        assert!(kinds().by_flag("sqlite").is_none());
        // A kind without a flag is named on the command line by its key.
        assert_eq!(kinds().by_cli_name("sqlite").map(cli_name), Some("sqlite"));
        assert_eq!((list.flagged().count(), kinds().flagged().count()), (1, 12));
        assert!(list.secret_files_of(&object(json!({"echo": [{}, 1]}))).is_empty());
        for (allow, count) in [
            (json!("any"), "everything allowed"),
            (json!([]), "no rules"),
            (json!(["a", "b"]), "2 rules"),
        ] {
            let target = object(json!({"allow": allow}));
            assert_eq!(count_of(&EchoKind, &target, &Opened::default(), None), count);
        }
        assert_eq!(EchoKind.check_input(&["say".into(), "hi".into()]), json!("say hi"));
        assert_eq!(EchoKind.tunnel_way(), TunnelWay::None);
        assert!(EchoKind.close_limit().is_none() && EchoKind.ports(&[]).is_none() && !EchoKind.brokered());
    }

    // test/target-count.test.js: a count of its own.
    struct Counting(fn() -> Option<String>);

    #[rustfmt::skip]
    impl Kind for Counting {
        fn names(&self) -> &'static Names { EchoKind.names() }
        fn tool(&self) -> &'static Tool { EchoKind.tool() }
        fn definition(&self) -> Value { EchoKind.definition() }
        fn tool_bullet(&self) -> &'static str { "" }
        fn sample(&self) -> Vec<Object> { Vec::new() }
        fn validate(&self, entry: &Object, _: &str, _: &mut ValidateCtx<'_>) -> Checked<Object> { Ok(entry.clone()) }
        fn opening_message(&self, _: &Object, _: Option<&str>) -> String { String::new() }
        fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> { EchoKind.open(target, ctx) }
        fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object { EchoKind.record(opened, ctx) }
        fn down_message(&self, _: &Object, _: &str, _: &Opened) -> String { String::new() }
        fn back_message(&self) -> &'static str { "" }
        fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided { EchoKind.decide(target, input, env) }
        fn command(&self, target: &Object, decided: &Decided, ctx: &CommandCtx<'_>) -> Result<Spawn, String> { EchoKind.command(target, decided, ctx) }
        fn agent_section(&self, _: &Object) -> String { String::new() }
        fn count(&self, _: &Object, _: &Opened, _: Option<&[&Opened]>) -> Option<String> { (self.0)() }
    }

    fn counted(count: fn() -> Option<String>) -> String {
        count_of(
            &Counting(count),
            &object(json!({"allow": ["a"]})),
            &Opened::default(),
            None,
        )
    }

    #[test]
    fn a_count_that_gives_no_text_falls_back_to_the_rules() {
        assert_eq!(counted(|| Some(String::new())), "1 rule");
        assert_eq!(counted(|| None), "1 rule");
        assert_eq!(counted(|| Some("2 of 3 things".to_owned())), "2 of 3 things");
    }

    // A throw of Node is a panic here.
    #[test]
    fn a_count_that_fails_falls_back_to_the_rules() {
        assert_eq!(counted(|| panic!("no")), "1 rule");
    }

    // src/tools.js: the decision after a review
    #[test]
    fn a_reviewed_call_keeps_the_words_and_the_prefix() {
        let refused = allowlist::Refused {
            unmatched: true,
            ..allowlist::Refused::default()
        };
        let before = Decided {
            argv: Some(vec!["rm".into(), "x".into()]),
            prefix: Some("sudo".into()),
            not_reviewed: Some("n".into()),
            run: object(json!({"a": 1})),
            ..allowlist::Decision::Refused(refused).into()
        };
        let after = before.reviewed();
        assert_eq!(
            after.ruled,
            allowlist::Decision::Allowed {
                rule: "review".into(),
                trace: None
            }
        );
        assert_eq!(
            (after.argv, after.command.as_deref(), after.prefix.as_deref()),
            (before.argv, Some("rm x"), Some("sudo"))
        );
        assert!(after.not_reviewed.is_none() && after.run.is_empty());
    }

    // The order of the keys of the JavaScript, which the recorded answers are compared in.
    #[test]
    fn a_decision_is_written_as_the_javascript_writes_it() {
        let trace = Some(allowlist::Trace::new("allow", Some(0), Vec::new()));
        let allowed = Decided {
            argv: Some(vec!["ls".into()]),
            ..allowlist::Decision::Allowed {
                rule: "ls".into(),
                trace: trace.clone(),
            }
            .into()
        };
        let written = |decided: &Decided| crate::js::stringify(&decided.to_json());
        assert_eq!(
            written(&allowed),
            r#"{"allowed":true,"rule":"ls","argv":["ls"],"trace":{"by":"allow","at":0,"marks":[]}}"#
        );
        let refused = allowlist::Refused {
            reason: "r".into(),
            short: "s".into(),
            unmatched: true,
            trace,
            ..allowlist::Refused::default()
        };
        let refused = Decided {
            argv: Some(vec!["rm".into()]),
            not_reviewed: Some("n".into()),
            ..allowlist::Decision::Refused(refused).into()
        };
        assert_eq!(
            written(&refused),
            r#"{"allowed":false,"reason":"r","short":"s","unmatched":true,"trace":{"by":"allow","at":0,"marks":[]},"argv":["rm"],"notReviewed":"n"}"#
        );
        let ssh = Decided {
            command: Some("ls".into()),
            prefix: Some("sudo".into()),
            run: object(json!({"a": 1})),
            ..allowlist::Decision::Allowed {
                rule: "ls".into(),
                trace: None,
            }
            .into()
        };
        assert_eq!(
            written(&ssh),
            r#"{"allowed":true,"rule":"ls","command":"ls","prefix":"sudo","run":{"a":1}}"#
        );
    }

    // A stop that is there already ends a wait at once; a sender that is gone is no stop.
    #[tokio::test]
    async fn a_wait_ends_only_for_a_stop() {
        let soon = |stop: Stop| tokio::time::timeout(Duration::from_millis(50), stopped(stop));
        let (send, stop) = watch::channel(true);
        assert!(soon(stop.clone()).await.is_ok());
        drop(send);
        assert!(soon(stop).await.is_ok());
        let (send, stop) = watch::channel(false);
        assert!(soon(stop.clone()).await.is_err());
        drop(send);
        assert!(soon(stop).await.is_err());
        let (send, stop) = watch::channel(false);
        let wait = tokio::spawn(stopped(stop));
        send.send(true).unwrap();
        wait.await.unwrap();
    }

    #[test]
    fn no_debug_text_holds_a_secret() {
        let target = object(json!({"password": "hunter2"}));
        let opened = Opened {
            extras: target.clone(),
            target,
            ..Opened::default()
        };
        let secrets: Env = [("TOKEN".to_owned(), "hunter2".to_owned())].into_iter().collect();
        let input = json!("hunter2");
        let (_send, stop) = watch::channel(false);
        let call = CallCtx {
            env: &secrets,
            secrets: &secrets,
            time_limit: Duration::from_secs(1),
            max_bytes: 1,
            stop,
            input: &input,
            opened: &opened,
        };
        let performed = Performed {
            stdout: "hunter2".into(),
            ..Performed::default()
        };
        let spawn = Spawn {
            env: secrets.clone(),
            input: Some(b"hunter2".to_vec()),
            ..Spawn::default()
        };
        let way = Object::new();
        let login = PasswordLogin {
            askpass: &NoAskpass,
            way: &way,
            value: "hunter2",
            reconnect: false,
        };
        let hide: Hide = Arc::new(str::to_owned);
        let master = MasterOpen {
            socket: "s",
            host: "web1",
            extra: &[],
            identity_file: None,
            options: &[],
            stop: None,
            batch: false,
            login: Some(login),
            hide,
        };
        for text in [
            format!("{master:?}"),
            format!("{:?}", master.login),
            format!("{opened:?}"),
            format!("{call:?}"),
            format!("{performed:?}"),
            format!("{spawn:?}"),
        ] {
            assert!(!text.contains("hunter2") && !text.contains("104, 117"), "{text}");
        }
    }

    // What the core gets from a kind, a tunnel and a list of kinds that have none of the optional fields.
    #[tokio::test]
    async fn the_defaults_of_a_kind_and_of_a_tunnel() {
        let list = kinds();
        let kind = list.by_key("ssh").unwrap();
        assert!(list.shared("ssh").is_some() && list.shared("none").is_none() && list.by_tool("ssh_exec").is_some());
        let (target, env, value) = (Object::new(), Env::default(), Value::Null);
        let opened = Opened::default();
        let decided = kind.decide(&target, &value, &env);
        assert!(!decided.is_allowed() && kind.listed());
        assert!(kind.audited_detail(&value).is_none() && kind.detail_text(&target).is_none());
        assert!(kind.free_sample(&BTreeSet::new()).is_none() && kind.ports(&[]).is_none());
        assert!(kind.secret_files(&[]).is_empty() && kind.reap_stale("/nowhere", &env).await.is_empty());
        assert!(kind.prepare(&[], &env).unwrap().is_empty());
        assert!(kind.password_way(&target).is_none() && !kind.ssh_may_ask(&target));
        assert!(kind.count(&target, &opened, None).is_none() && kind.close_limit().is_none());
        kind.close(&opened, &env).await;
        kind.on_close_timeout(&opened);
        assert!(kind.session_files(&[], &env).is_empty());
        assert_eq!(kind.state(&target, &env).await, "up");
        let (_send, stop) = watch::channel(false);
        let check = || CheckCtx {
            env: &env,
            secrets: &env,
            time_limit: Duration::ZERO,
            stop: stop.clone(),
            opened: &opened,
            extra_ca_bundle: None,
        };
        let said = kind.doctor(check()).await;
        assert_eq!((said.ok, said.detail.as_str(), said.way_out), (true, "opened", None));
        assert_eq!(kind.probe(&target, check()).await, None);
        let ctx = CommandCtx {
            dir: "/nowhere",
            env: &env,
            session: &target,
            input: &value,
        };
        assert!(kind.command(&target, &decided, &ctx).is_err());
        assert!(kind.words_not_for_review(&[]).is_none() && kind.not_for_review(&[]).is_none());
        assert!(kind.review_server_check(&target, &target) && kind.scrub_dirs(&[]).is_empty());
        assert_eq!(kind.scrub_text("x".into(), &[]), "x");
        let ctx = ForCheckCtx {
            env: &env,
            secret_files: &[],
            secret_files_problem: None,
            route: None,
        };
        assert_eq!(kind.for_check(&target, &ctx), Ok(Object::new()));
        assert!(kind.check_extra(&target, &decided).is_empty() && kind.rule_warnings(&target).is_none());
        let kube = list.by_key("kubernetes").unwrap();
        assert_eq!(kube.check_input(&["get".into(), "pods".into()]), json!(["get", "pods"]));
        assert!(!kind.has_word_places() && kind.word_places(&value).is_none());
        assert!(kind.list_fields(&target).is_empty() && kind.cut_hint().is_none() && !kind.brokered());
        let call = CallCtx {
            env: &env,
            secrets: &env,
            time_limit: Duration::ZERO,
            max_bytes: 0,
            stop: stop.clone(),
            input: &value,
            opened: &opened,
        };
        assert!(kind.perform(&target, &decided, call).await.is_err());
        assert_eq!(kind.secrets(&target), Secrets::default());
        assert!(kind.refused_reason(&opened).is_none() && kind.hidden_now(&opened).is_empty());
        assert!(kind.hidden_forms(&target, &env).is_empty() && kind.shown_secrets(&target).is_empty());
        assert!(kind.value_problem(&target, &env, false).is_none());
        assert_eq!(kind.tunnel_way(), TunnelWay::None);
        assert!(kind.tunnel_to(&target, &env).is_err() && kind.tunnel_problem(&target).is_none());

        struct NoTunnel;
        impl Tunnel for NoTunnel {}
        assert!(NoTunnel.address().is_none() && NoTunnel.hold().is_none());
        assert!(NoTunnel.connect().await.is_err());
        assert!(NoTunnel.run(&[], &[], Duration::ZERO, 0, stop, false).await.is_err());

        assert_eq!(OpenFailed::from("x".to_owned()).gave_secret, None);
        let say: Say = Arc::new(|_, _| {});
        let ssh = Arc::new(crate::stand_ins::StandInSsh::default());
        let files = Arc::new(crate::stand_ins::StandInFiles::default());
        let (_send, stop) = watch::channel(false);
        let open = OpenCtx {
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
            reconnect: true,
            extra_ca_bundle: None,
            verbose: false,
            in_screen: false,
            checking: false,
        };
        assert!(format!("{open:?}").contains("/run/x"));
        assert!(kind.open(&target, open).await.is_ok());
    }

    // test/secret-file.test.js: fetchPrivate looks the value up first, and writes nothing after a stop
    #[tokio::test]
    async fn a_private_file_of_a_connection_is_looked_up_first() {
        let files = StandInFiles::default();
        let found = |_: String| async { Ok("made-up".to_owned()) };
        let unset = |_: String| async { Err("KEY is not set".to_owned()) };
        let not_looked_up: Result<String, String> = Err("KEY was not looked up for this connection".into());
        let (target, key) = ("tunnel web1", "tunnel.identityFile");
        let none = None::<fn(String) -> std::future::Ready<Result<String, String>>>;
        let got = fetch_private(Some(&files), target, key, "/k", none, None).await;
        assert_eq!(got, Ok("/k".into()));
        let got = fetch_private(Some(&files), target, key, "secret KEY", none, None).await;
        assert_eq!(got, not_looked_up);
        let got = fetch_private(None, target, key, "secret KEY", Some(found), None).await;
        assert_eq!(got, not_looked_up);
        let got = fetch_private(Some(&files), target, key, "secret KEY", Some(unset), None).await;
        assert_eq!(got, Err("KEY is not set".into()));
        let (_send, stop) = watch::channel(true);
        let got = fetch_private(Some(&files), target, key, "secret KEY", Some(found), Some(stop)).await;
        assert_eq!(got, Err("stopped".into()));
        assert!(files.paths().is_empty(), "nothing was written");
        let got = fetch_private(Some(&files), target, key, "secret KEY", Some(found), None).await;
        assert_eq!(files.paths(), [got.unwrap()]);
    }

    #[test]
    fn a_read_of_the_store_hides_its_value() {
        let value = StoreRead::Value {
            value: json!("kept-to-itself"),
            written: "2026-01-02T03:04:05.000Z".into(),
        };
        let failed = StoreRead::Failed {
            error: "locked".into(),
            damaged: false,
        };
        assert_eq!(
            format!("{value:?} {failed:?} {:?}", StoreRead::Missing),
            "Value(***, 2026-01-02T03:04:05.000Z) Failed(locked, damaged false) Missing"
        );
    }
}
