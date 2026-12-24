//! `callTool` of src/tools.js: `list_targets`, and a call from the side of `ksproxy mcp`. The kinds that are not
//! brokered run their program here; a brokered call goes to `ksproxy start`.

use super::contain::{contain, contain_future};
use super::output::{self, Ended, Fit, Given};
use super::{
    CONNECTING_WHY, LIST_TARGETS, ROUTED_TOOL, ReviewRoute, Stderr, exposes, exposes_direct, js_string,
    kinds_of_session, review_route, scrub, session_of, session_tools, write_audit,
};
use crate::expose::Only;
use ksp_base::broker::{self, Answer, call_failed, call_refusal};
use ksp_base::checks::{DEFAULT_OUTPUT_KIB, output_kib};
use ksp_base::local_folder::{self, FOLDER_HOLDS_PROTECTED};
use ksp_base::session::{self, SESSION_FILE};
use ksp_base::text::clip;
use ksp_base::traits::{
    self, CallOptions, Certainty, CommandCtx, Decided, Detail, Kind, Kinds, REVIEW_WAIT, Reviewed, SessionLink, Stop,
};
use ksp_base::{Env, Object, allowlist, exec, js, own, paths, rules_id};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::future::Future;
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;
use tokio::sync::watch;

// How much longer than the call's own time limit the mcp side waits for start: the review and the grace after it.
const CALL_MARGIN: Duration = Duration::from_millis(75_000);
// How often the session of a program that runs here is looked at.
const SESSION_LOOK: Duration = Duration::from_millis(1000);
// The reason of a call that the stop of its session ended.
pub(super) const STOPPED_DURING: &str = "the session stopped during the call";

/// How two answers are shown to the agent. It changes no decision and nothing in the log. The default is the view of
/// one project: a target has its short name.
#[derive(Debug, Default, Clone)]
pub struct View {
    /// The project that the name of a target is shown with, such as `shop/`.
    pub prefix: Option<String>,
    /// The answer while the session is not live, in place of the one that names the command to start it.
    pub gone: Option<String>,
}

impl View {
    // `${project}/${short}`; without a project the value itself.
    fn target(&self, short: &str) -> String {
        format!("{}{short}", self.prefix.as_deref().unwrap_or_default())
    }
}

/// The TLS key file of a listener that runs on the state folder of `env`, or None: `withListenerKey` of src/tools.js
/// reads it from listen.json. It is that of the part wire (`listen_status::key_file`), which every program gives.
pub type KeyFile = dyn Fn(&Env) -> Option<String> + Send + Sync;

/// What a call is made with.
pub struct CallContext<'a> {
    pub kinds: &'a Kinds,
    /// The way to the running session, for its reviewer and for a brokered call.
    pub link: &'a dyn SessionLink,
    pub env: &'a Env,
    pub stderr: &'a Stderr<'a>,
    /// `{ from, client }` of a call that came over the network.
    pub origin: Option<Object>,
    /// Turns true to end a program that runs here at once.
    pub signal: Option<Stop>,
    /// Turns true when the caller is about to end: it waits for `ksproxy start` no more.
    pub leave: Option<Stop>,
    pub view: View,
    /// True for a call that `ksproxy mcp` runs: a program that runs here ends with its session.
    pub watch_session: bool,
    /// What the caller sees, for a caller of `ksproxy expose`; None for everything.
    pub only: Option<Only>,
    /// The key file of a listener that runs, which no target may reach.
    pub key_file: &'a KeyFile,
    /// The system whose rules for folder names the scrub follows (`process.platform`): that of the machine, except in
    /// a test.
    pub platform: &'a str,
}

impl<'a> CallContext<'a> {
    /// The context with the defaults of `callTool`.
    pub fn new(
        kinds: &'a Kinds,
        link: &'a dyn SessionLink,
        env: &'a Env,
        stderr: &'a Stderr<'a>,
        key_file: &'a KeyFile,
    ) -> Self {
        CallContext {
            kinds,
            link,
            env,
            stderr,
            key_file,
            only: None,
            origin: None,
            signal: None,
            leave: None,
            view: View::default(),
            watch_session: false,
            platform: paths::PLATFORM,
        }
    }
}

fn answer(text: impl Into<String>, is_error: bool) -> Answer {
    Answer {
        text: text.into(),
        is_error,
    }
}

// The fields that an origin adds to an audit entry: none for a local call.
pub(super) fn origin_fields(origin: Option<&Object>) -> Object {
    let mut out = Object::new();
    if let Some(origin) = origin {
        for key in ["from", "client"] {
            if let Some(value) = origin.get(key) {
                out.insert(key.to_owned(), value.clone());
            }
        }
    }
    out
}

/// What the reviewer said when it approved a call.
pub(super) type Approval = (Certainty, String);

/// The entry of one call, and its end in the log when it is refused.
pub(super) struct CallEntry<'a> {
    pub entry: Object,
    pub env: &'a Env,
    pub stderr: &'a Stderr<'a>,
    /// The log has the end of the call, or another process writes it.
    pub ended: bool,
}

// A call that ends in a panic has its log entry too: the panic unwinds through the call, which drops its entry.
impl Drop for CallEntry<'_> {
    fn drop(&mut self) {
        if !self.ended && std::thread::panicking() {
            let why = call_failed::FAILED;
            // Caught here: a second panic that leaves a drop would end the process.
            contain(|| self.refuse(why, "call failed", Some(why)));
        }
    }
}

impl CallEntry<'_> {
    pub fn set(&mut self, key: &str, value: impl Into<Value>) {
        self.entry.insert(key.to_owned(), value.into());
    }

    /// A refusal, audited: `reason` is what the log says, `short` its short form.
    pub fn refuse(&mut self, text: impl Into<String>, short: &str, reason: Option<&str>) -> Answer {
        let text = text.into();
        if !self.entry.contains_key("callId") {
            self.set("callId", new_call_id());
        }
        let mut entry = self.entry.clone();
        entry.insert("decision".into(), "refused".into());
        entry.insert("reason".into(), reason.unwrap_or(&text).into());
        entry.insert("short".into(), short.into());
        self.ended = true;
        write_audit(self.env, &entry, self.stderr);
        answer(text, true)
    }

    /// Just before an allowed call runs: a new callId, and the call_start entry, so that a call cut off by a killed
    /// process still has a line in the log.
    pub fn start(&mut self, reviewed: Option<&Approval>) {
        self.set("callId", new_call_id());
        self.write("call_start", allowed_fields(reviewed));
    }

    /// Writes the entry with `event` and these fields after its own. `call` is its end.
    pub fn write(&mut self, event: &str, fields: Object) {
        self.ended |= event == "call";
        let mut entry = self.entry.clone();
        entry.insert("event".into(), event.into());
        entry.extend(fields);
        write_audit(self.env, &entry, self.stderr);
    }
}

fn new_call_id() -> String {
    // Without the random source there is no id to tell two calls apart; the call is still logged.
    paths::random_hex(8).unwrap_or_default()
}

// The fields of an allowed call: the decision, and what the reviewer said when a model approved it.
pub(super) fn allowed_fields(reviewed: Option<&Approval>) -> Object {
    let mut out = Object::new();
    out.insert("decision".into(), "allowed".into());
    if let Some((certainty, reason)) = reviewed {
        out.insert(
            "review".into(),
            json!({"certainty": certainty.as_str(), "reason": reason}),
        );
    }
    out
}

/// The decision of the kind, made while marking, and the fields that every entry of the call has from then on: the rule
/// that decided it and the version of the rules.
pub(super) fn decide_marked(kind: &dyn Kind, target: &Object, input: &Value, env: &Env) -> Option<(Decided, Object)> {
    // A decision can take long (regex rules), so the other calls of the runtime go on beside it.
    let decided = tokio::task::block_in_place(|| contain(|| allowlist::marked(|| kind.decide(target, input, env))));
    let mut decided = decided?;
    let mut fields = Object::new();
    let allow = target.get("allow").unwrap_or(&Value::Null);
    if let Some(at) = rules_id::rule_at_of(&decided.to_json(), allow) {
        fields.insert("ruleAt".into(), at.into());
    }
    if let Some(version) = rules_id::target_rules_id(kind.names().key, target) {
        fields.insert("rulesVersion".into(), version.into());
    }
    match &mut decided.ruled {
        allowlist::Decision::Allowed { trace, .. } => *trace = None,
        allowlist::Decision::Refused(refused) => refused.trace = None,
    }
    Some((decided, fields))
}

/// What a refusal of a call says: the text for the agent, the short text and the reason of the log.
pub(super) struct Refusal {
    pub text: String,
    pub short: String,
    pub reason: String,
}

/// The decision after the reviewer was asked when review applies: the decision to go on with and what the reviewer
/// said, or the refusal. `ask` asks the reviewer about a subject.
pub(super) async fn review_step<F>(
    kind: &dyn Kind,
    name: &str,
    first: Decided,
    review_on: bool,
    ask: impl FnOnce(Value) -> F,
) -> Result<(Decided, Option<Approval>), Refusal>
where
    F: Future<Output = Reviewed>,
{
    let word = kind.names().word;
    let refused = match &first.ruled {
        allowlist::Decision::Allowed { .. } => return Ok((first, None)),
        allowlist::Decision::Refused(refused) => refused,
    };
    let (reason, short) = (refused.reason.clone(), refused.short.clone());
    let route = review_route(
        kind,
        false,
        refused.unmatched,
        first.not_reviewed.as_deref(),
        first.argv.as_deref(),
        review_on,
    );
    let start = format!("REFUSED ({word} {}): ", clip(name, 64));
    match route {
        Some(ReviewRoute::Argv(argv)) => {
            let subject = json!({"kind": kind.names().key, "name": name, "argv": argv});
            // A reviewer that fails is one that is not available, and the refusal is logged.
            let failed = || Reviewed::Not {
                short: "review not available".to_owned(),
            };
            match contain_future(async { ask(subject).await })
                .await
                .unwrap_or_else(failed)
            {
                Reviewed::Approved { certainty, reason } => Ok((first.reviewed(), Some((certainty, reason)))),
                Reviewed::Not { short } => Err(Refusal {
                    text: format!("{start}{reason}. The reviewer did not approve it."),
                    short,
                    reason,
                }),
            }
        }
        route => {
            let reason = match route {
                Some(ReviewRoute::Note(note)) => format!("{reason}. {note}"),
                _ => reason,
            };
            Err(Refusal {
                text: format!("{start}{reason}"),
                short,
                reason,
            })
        }
    }
}

// The call as the audit records it: the text or the list of texts when it has that type, what the kind keeps of an
// object, else null.
pub(super) fn audited_detail(kind: &dyn Kind, detail: Option<&Value>) -> Value {
    let Some(detail) = detail else { return Value::Null };
    let fits = match kind.tool().detail {
        Detail::Text => detail.is_string(),
        Detail::Words => detail
            .as_array()
            .is_some_and(|words| words.iter().all(Value::is_string)),
        Detail::Object => {
            return detail
                .is_object()
                .then(|| kind.audited_detail(detail))
                .flatten()
                .unwrap_or_default();
        }
    };
    if fits { detail.clone() } else { Value::Null }
}

/// None when the call has the type the tool takes, else the text of the refusal.
pub(super) fn detail_problem(kind: &dyn Kind, detail: Option<&Value>) -> Option<&'static str> {
    match kind.tool().detail {
        Detail::Object => {
            (!detail.is_some_and(Value::is_object)).then_some("invalid arguments: the request must be an object")
        }
        Detail::Text => {
            (!detail.is_some_and(Value::is_string)).then_some("invalid arguments: command must be a string")
        }
        Detail::Words => {
            let words = detail.and_then(Value::as_array);
            let good = words.is_some_and(|w| !w.is_empty() && w.iter().all(Value::is_string));
            (!good).then_some("invalid arguments: args must be a non-empty array of strings")
        }
    }
}

/// What an internal error says in place of the text of a panic.
pub(crate) const UNCARRIED: &str = "the call could not be carried out";

const NULL_TARGET: &str = "Cannot read properties of null (reading 'kind')";

fn field<'a>(target: &'a Value, key: &str) -> Option<&'a Value> {
    target.as_object().and_then(|t| t.get(key))
}

fn list_of(session: &Object) -> &[Value] {
    session
        .get("targets")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

// The names of the open targets of a kind, as the view shows them.
fn list_open(session: &Object, kind: &str, view: &View, only: Option<&Only>) -> Result<String, String> {
    let mut names = Vec::new();
    for target in list_of(session) {
        if target.is_null() {
            return Err(NULL_TARGET.to_owned());
        }
        if field(target, "kind").is_none_or(|k| k != kind) {
            continue;
        }
        let name = field(target, "name");
        if !exposes(only, Some(&kind.into()), name) {
            continue;
        }
        names.push(match (&view.prefix, name) {
            // In a list, a name that is missing or null is written as nothing.
            (None, None | Some(Value::Null)) => String::new(),
            (None, Some(name)) => js_string(name).ok_or("Cannot convert object to primitive value")?,
            (Some(prefix), None) => format!("{prefix}undefined"),
            (Some(prefix), Some(name)) => {
                format!(
                    "{prefix}{}",
                    js_string(name).ok_or("Cannot convert object to primitive value")?
                )
            }
        });
    }
    Ok(if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    })
}

/// The state of a target of the session now, as `list_targets` shows it; None when it has none.
pub async fn target_state(kinds: &Kinds, target: &Value, env: &Env) -> Option<Value> {
    let recorded = field(target, "state");
    if recorded.is_some_and(|s| s == "connecting") {
        return recorded.cloned();
    }
    let kind = field(target, "kind")
        .and_then(Value::as_str)
        .and_then(|key| kinds.by_key(key));
    let Some(kind) = kind else { return Some("error".into()) };
    // A brokered target has no state of its own on this side: the recorded one while the call socket accepts.
    if kind.brokered() {
        let up = match paths::call_socket_path(env) {
            Ok(socket) => broker::call_socket_open(&socket).await,
            Err(_) => false,
        };
        return if up { recorded.cloned() } else { Some("down".into()) };
    }
    let target = target.as_object()?;
    Some(kind.state(target, env).await.into())
}

// Runs the futures at the same time and gives what they give, in their order.
pub(crate) async fn join_all<F: Future>(futures: Vec<F>) -> Vec<F::Output> {
    let mut waiting: Vec<Option<Pin<Box<F>>>> = futures.into_iter().map(|f| Some(Box::pin(f))).collect();
    let mut done: Vec<Option<F::Output>> = waiting.iter().map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut left = false;
        for (slot, out) in waiting.iter_mut().zip(done.iter_mut()) {
            if let Some(future) = slot {
                match future.as_mut().poll(cx) {
                    Poll::Ready(value) => {
                        *out = Some(value);
                        *slot = None;
                    }
                    Poll::Pending => left = true,
                }
            }
        }
        if left { Poll::Pending } else { Poll::Ready(()) }
    })
    .await;
    done.into_iter().flatten().collect()
}

async fn listed_target(kinds: &Kinds, target: &Value, env: &Env) -> Result<Value, String> {
    if target.is_null() {
        return Err(NULL_TARGET.to_owned());
    }
    let mut out = Object::new();
    let copy = |out: &mut Object, key: &str, value: Option<&Value>| {
        if let Some(value) = value {
            out.insert(key.to_owned(), value.clone());
        }
    };
    for key in ["kind", "name", "description"] {
        copy(&mut out, key, field(target, key));
    }
    let state = target_state(kinds, target, env).await;
    copy(&mut out, "state", state.as_ref());
    copy(&mut out, "allow", field(target, "allow"));
    let block = field(target, "block").filter(|b| b.as_array().is_some_and(|b| !b.is_empty()));
    copy(&mut out, "block", block);
    if field(target, "review") == Some(&Value::Bool(true)) {
        out.insert("review".into(), true.into());
    }
    let kib = output_kib(target);
    if kib != DEFAULT_OUTPUT_KIB {
        out.insert("outputLimit".into(), format!("{kib} KiB per stream").into());
    }
    let kind = field(target, "kind")
        .and_then(Value::as_str)
        .and_then(|key| kinds.by_key(key));
    if let (Some(kind), Some(target)) = (kind, target.as_object()) {
        out.extend(kind.list_fields(target));
    }
    Ok(out.into())
}

/// The targets of a live session as `list_targets` shows them, each with its state now. First one entry, event list, is
/// written to the log of `env`, the project of the session.
pub async fn listed_targets(
    kinds: &Kinds,
    session: &Object,
    env: &Env,
    stderr: &Stderr<'_>,
    origin: Option<&Object>,
    only: Option<&Only>,
) -> Result<Vec<Value>, String> {
    let mut entry = Object::new();
    entry.insert("event".into(), "list".into());
    entry.extend(origin_fields(origin));
    write_audit(env, &entry, stderr);
    let seen = |target: &&Value| target.is_null() || exposes(only, field(target, "kind"), field(target, "name"));
    let kinds = kinds_of_session(kinds, &kinds_part(session));
    let targets = list_of(session)
        .iter()
        .filter(seen)
        .map(|t| listed_target(&kinds, t, env))
        .collect();
    join_all(targets).await.into_iter().collect()
}

// The part of a session that names its own kinds.
fn kinds_part(session: &Object) -> Value {
    json!({"kinds": session.get("kinds")})
}

async fn list_targets(session: &Object, ctx: &CallContext<'_>) -> Result<Answer, String> {
    let only = ctx.only.as_ref();
    let targets = listed_targets(ctx.kinds, session, ctx.env, ctx.stderr, ctx.origin.as_ref(), only).await?;
    let mut out = Object::new();
    if let Some(started) = session.get("startedAt") {
        out.insert("startedAt".into(), started.clone());
    }
    out.insert("targets".into(), targets.into());
    Ok(answer(js::stringify_pretty(&out.into()), false))
}

// Whether the session runs no more: its process has ended, its file or the folder of it is missing, or the file is that
// of another session.
fn session_gone(dir: &str, session: &Object) -> bool {
    let alive = session
        .get("pid")
        .and_then(session::pid_of)
        .is_some_and(session::pid_alive);
    if !alive {
        return true;
    }
    let text = match std::fs::read(js::path::join(&[dir, SESSION_FILE])) {
        Ok(text) => text,
        Err(error) => return error.kind() == std::io::ErrorKind::NotFound,
    };
    let Ok(now) = js::parse_lossy(&String::from_utf8_lossy(&text)) else {
        return false;
    };
    ["pid", "processStartedAt", "startedAt"].into_iter().any(|key| {
        match (now.get(key), session.get(key)) {
            (None, None) => false,
            // `!==`: an object or a list read anew equals none.
            (Some(a), Some(b)) => a != b || a.is_object() || a.is_array(),
            _ => true,
        }
    })
}

/// The target with the key file of a listener that runs among its protected files, for the kinds that have that list.
pub(super) fn with_listener_key<'a>(target: &'a Object, env: &Env, key_file: &KeyFile) -> Cow<'a, Object> {
    if !target.get("protected").is_some_and(Value::is_array) {
        return Cow::Borrowed(target);
    }
    let Some(file) = key_file(env) else {
        return Cow::Borrowed(target);
    };
    let mut guarded = target.clone();
    if let Some(Value::Array(protected)) = guarded.get_mut("protected") {
        protected.push(file.into());
    }
    Cow::Owned(guarded)
}

// Whether the folder of a local target holds the key file of a listener, and nothing that it keeps already: such a call
// is refused with the text with which start refuses a folder that holds a protected file.
fn holds_listener_key(kind: &dyn Kind, guarded: &Object, target: &Object, env: &Env, platform: &str) -> bool {
    let problem = |of: &Object| {
        let cwd = of.get("cwd").and_then(Value::as_str).unwrap_or_default();
        let protected = of.get("protected").and_then(Value::as_array).into_iter().flatten();
        let protected: Vec<String> = protected.filter_map(|file| file.as_str().map(str::to_owned)).collect();
        local_folder::local_folder_problem(cwd, env, &protected, platform)
    };
    kind.names().key == "local"
        && problem(guarded).is_some_and(|why| why == FOLDER_HOLDS_PROTECTED)
        && problem(target).is_none()
}

// Ends when `stop` turns true; never when there is none or it can no longer turn.
pub(super) async fn stop_of(stop: Option<Stop>) {
    match stop {
        Some(stop) => traits::stopped(stop).await,
        None => std::future::pending().await,
    }
}

// Runs the program. `signal` and the end of the session kill it. Also gives whether the session ended.
async fn run_call(
    ctx: &CallContext<'_>,
    dir: &str,
    session: &Object,
    spec: &ksp_base::traits::Spawn,
    mut options: exec::Options<'_>,
) -> (exec::Ran, bool) {
    let args: Vec<&str> = spec.args.iter().map(String::as_str).collect();
    let (send, stop) = watch::channel(ctx.signal.as_ref().is_some_and(|s| *s.borrow()));
    options.stop = Some(stop);
    let mut gone = false;
    let watching = async {
        let look = async {
            if ctx.watch_session {
                loop {
                    tokio::time::sleep(SESSION_LOOK).await;
                    if session_gone(dir, session) {
                        break;
                    }
                }
            } else {
                std::future::pending().await
            }
        };
        tokio::select! {
            () = stop_of(ctx.signal.clone()) => {}
            () = look => gone = true,
        }
        send.send_replace(true);
        // The run ends it; this never gives a result of its own.
        std::future::pending::<exec::Ran>().await
    };
    let ran = tokio::select! {
        ran = exec::run(&spec.program, &args, options) => ran,
        ran = watching => ran,
    };
    (ran, gone)
}

// The call in the arguments: the one argument of the tool, or for a tool whose call is an object, every argument but the
// target name and the time limit.
fn detail_of(kind: &dyn Kind, args: &Object) -> Option<Value> {
    let tool = kind.tool();
    if !matches!(tool.detail, Detail::Object) {
        return args.get(tool.detail_key).cloned();
    }
    let rest = args
        .iter()
        .filter(|(key, _)| key.as_str() != tool.name_key && key.as_str() != "timeout_seconds")
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect::<Object>();
    Some(rest.into())
}

// Undefined, or a whole number from 1 to 600.
fn time_limit(value: Option<&Value>) -> Option<u64> {
    match value {
        None => Some(60),
        Some(value) => {
            let number = value
                .as_f64()
                .filter(|n| n.fract() == 0.0 && (1.0..=600.0).contains(n))?;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            Some(number as u64)
        }
    }
}

async fn exec_tool(
    tool: &str,
    args: &Object,
    session: &Object,
    dir: &str,
    ctx: &CallContext<'_>,
) -> Result<Answer, String> {
    let kinds = kinds_of_session(ctx.kinds, &kinds_part(session));
    let kind = kinds.by_tool(tool).ok_or_else(|| format!("unknown tool: {tool}"))?;
    let names = kind.names();
    let (name_key, detail_key) = (kind.tool().name_key, kind.tool().detail_key);
    let name = args.get(name_key);
    let detail = detail_of(kind, args);
    let audited = match name {
        None => "undefined".to_owned(),
        Some(name) => js_string(name).map_or_else(|| "(unprintable)".to_owned(), |n| clip(&n, 64)),
    };
    let mut entry = Object::new();
    entry.insert("event".into(), "call".into());
    entry.insert("tool".into(), tool.into());
    entry.insert("kind".into(), names.label.into());
    entry.insert("target".into(), audited.into());
    // The call as the log records it is made apart, so that an attempt is logged even when that fails.
    let recorded = contain(|| audited_detail(kind, detail.as_ref()));
    let unwritten = recorded.is_none();
    entry.insert(detail_key.into(), recorded.unwrap_or_default());
    entry.extend(origin_fields(ctx.origin.as_ref()));
    let mut call = CallEntry {
        entry,
        env: ctx.env,
        stderr: ctx.stderr,
        ended: false,
    };

    if unwritten {
        let text = "invalid arguments: the call could not be written to the log";
        return Ok(call.refuse(text, "invalid arguments", None));
    }
    let Some(name) = name.and_then(Value::as_str) else {
        let text = format!("invalid arguments: {name_key} must be a string");
        return Ok(call.refuse(text, "invalid arguments", None));
    };
    if let Some(problem) = detail_problem(kind, detail.as_ref()) {
        return Ok(call.refuse(problem, "invalid arguments", None));
    }
    let Some(seconds) = time_limit(args.get("timeout_seconds")) else {
        let text = "invalid arguments: timeout_seconds must be an integer from 1 to 600";
        return Ok(call.refuse(text, "invalid arguments", None));
    };
    let detail = detail.unwrap_or_default();

    let mut found = None;
    for target in list_of(session) {
        if target.is_null() {
            return Err(NULL_TARGET.to_owned());
        }
        if field(target, "kind").is_some_and(|k| k == names.key) && field(target, "name").is_some_and(|n| n == name) {
            found = target.as_object();
            break;
        }
    }
    let shown_to_caller = |_: &&Object| exposes(ctx.only.as_ref(), Some(&names.key.into()), Some(&name.into()));
    let hidden = found.is_some_and(|target| !shown_to_caller(&target));
    let Some(target) = found.filter(shown_to_caller) else {
        // The log keeps the short names, whatever the view shows.
        let unknown = |view: &View| -> Result<String, String> {
            let shown = clip(&view.target(name), 64);
            let open = list_open(session, names.key, view, ctx.only.as_ref())?;
            Ok(format!("unknown {} \"{shown}\". Open targets: {open}", names.noun))
        };
        let (text, logged) = (unknown(&ctx.view)?, unknown(&View::default())?);
        if hidden {
            return Ok(call.refuse(text, "not exposed", Some("this target is not exposed")));
        }
        return Ok(call.refuse(text, "unknown target", Some(&logged)));
    };
    if target.get("state").is_some_and(|s| s == "connecting") {
        let text = call_refusal(CONNECTING_WHY, Some((names.word, name))).text;
        return Ok(call.refuse(text, "target reconnecting", Some(CONNECTING_WHY)));
    }
    if kind.brokered() {
        return Ok(send_call(ctx, &mut call, kind, session, name, detail, seconds).await);
    }

    let guarded = with_listener_key(target, ctx.env, ctx.key_file);
    let changed = matches!(guarded, Cow::Owned(_));
    if changed && holds_listener_key(kind, &guarded, target, ctx.env, ctx.platform) {
        let text = call_refusal(FOLDER_HOLDS_PROTECTED, Some((names.word, name))).text;
        return Ok(call.refuse(text, "folder not allowed", Some(FOLDER_HOLDS_PROTECTED)));
    }
    let Some((first, fields)) = decide_marked(kind, &guarded, &detail, ctx.env) else {
        let text = "internal error: the call could not be decided";
        return Ok(call.refuse(text, "internal error", None));
    };
    let review_on = target.get("review") == Some(&Value::Bool(true));
    let ask = |subject: Value| async move {
        match paths::review_socket_path(ctx.env) {
            Ok(socket) => ctx.link.review(&socket, &subject, REVIEW_WAIT, ctx.leave.clone()).await,
            Err(_) => Reviewed::Not {
                short: "review not available".to_owned(),
            },
        }
    };
    let step = review_step(kind, name, first, review_on, ask).await;
    call.entry.extend(fields);
    let (decided, reviewed) = match step {
        Ok(step) => step,
        Err(no) => return Ok(call.refuse(no.text, &no.short, Some(&no.reason))),
    };
    if reviewed.is_some() {
        call.set("ruleAt", rules_id::REVIEW_AT);
    }

    // The limit comes from the session file, which start wrote from the inventory; it is never more than 4 MiB.
    let visible = output::visible_limit(&Value::Object(target.clone()));
    let spec = kind.command(
        &guarded,
        &decided,
        &CommandCtx {
            dir,
            env: ctx.env,
            session,
            input: &detail,
        },
    )?;
    call.start(reviewed.as_ref());
    let mut options = exec::Options::new(&spec.env);
    options.cwd = spec.cwd.as_deref();
    options.input.clone_from(&spec.input);
    options.timeout = Duration::from_secs(seconds);
    options.max_bytes = output::read_limit::<&str>(visible, &[]);
    options.tail_bytes = output::END_RING;
    let (ran, gone) = run_call(ctx, dir, session, &spec, options).await;
    let signalled = ctx.signal.as_ref().is_some_and(|s| *s.borrow());
    // The session ended first: its end is in the log as that of a brokered call that the stop of the session ended.
    if gone && !signalled {
        let text = call_refusal(STOPPED_DURING, Some((names.word, name))).text;
        return Ok(call.refuse(text, "session stopped", Some(STOPPED_DURING)));
    }
    let mut fields = allowed_fields(reviewed.as_ref());
    for (key, value) in [
        ("exitCode", json!(ran.exit_code)),
        ("timedOut", ran.timed_out.into()),
        ("spawnError", json!(ran.spawn_error)),
        ("durationMs", ran.duration_ms.into()),
        ("stdoutBytes", ran.stdout_bytes.into()),
        ("stderrBytes", ran.stderr_bytes.into()),
    ] {
        fields.insert(key.to_owned(), value);
    }
    call.write("call", fields);

    let whole = Value::Object(session.clone());
    let insensitive = paths::is_case_insensitive(ctx.platform);
    let scrub = |text: &str| scrub::scrub_output(ctx.kinds, text, &whole, ctx.env, insensitive, ctx.platform);
    let cut_folder = |text: &str| scrub::drop_cut_folder(ctx.kinds, text, &whole, ctx.env, insensitive, ctx.platform);
    let fit = Fit {
        values: &[],
        limit: output::read_limit::<&str>(visible, &[]),
        scrub: &scrub,
        cut_folder: &cut_folder,
        visible,
        ended: !ran.timed_out && !ran.cut_off && !signalled,
    };
    let ended = Ended {
        spawn_error: ran.spawn_error.as_deref(),
        timed_out: ran.timed_out,
        exit_code: ran.exit_code,
    };
    let shown = || {
        let given = |bytes: &[u8], total: u64, tail: &Option<Vec<u8>>| {
            let text = String::from_utf8_lossy(bytes).into_owned();
            let tail = tail.clone().unwrap_or_default();
            let given = Given::Counted {
                text: &text,
                total,
                tail: &tail,
            };
            output::fit_stream(&given, &fit, false)
        };
        let streams = [
            given(&ran.stdout, ran.stdout_bytes, &ran.stdout_tail)?,
            given(&ran.stderr, ran.stderr_bytes, &ran.stderr_tail)?,
        ];
        output::streams_text(&ended, &streams, visible, kind.cut_hint(), seconds, &fit)
    };
    let is_error = ran.timed_out || ran.spawn_error.is_some() || ran.exit_code != Some(0);
    // A kind that panics over its scrub: the call has run and is logged, and no output is shown.
    Ok(match contain(shown).flatten() {
        Some(text) => answer(text, is_error),
        None => output_failed(&ended, seconds),
    })
}

/// The hiding or the scrub failed: the call has run and is audited by then, so the answer says what ran, and no output.
pub(super) fn output_failed(ended: &Ended<'_>, seconds: u64) -> Answer {
    let first = output::format_result(ended, "", "", seconds, &[]);
    answer(format!("{first}\nthe output could not be shown"), true)
}

// A brokered call goes to `ksproxy start`, which decides it and writes its entry. A call that start never runs is
// audited here, as start cannot audit it.
async fn send_call(
    ctx: &CallContext<'_>,
    call: &mut CallEntry<'_>,
    kind: &dyn Kind,
    session: &Object,
    name: &str,
    detail: Value,
    seconds: u64,
) -> Answer {
    let word = kind.names().word;
    let Ok(socket) = paths::call_socket_path(ctx.env) else {
        let text = call_refusal(call_failed::NO_ANSWER, Some((word, name))).text;
        return call.refuse(text, "session did not answer", Some(call_failed::NO_ANSWER));
    };
    let mut request = json!({"kind": kind.names().key, "name": name, "input": detail, "timeoutSeconds": seconds});
    if let (Some(origin), Some(request)) = (&ctx.origin, request.as_object_mut()) {
        request.insert("origin".into(), origin_fields(Some(origin)).into());
    }
    let options = CallOptions {
        word: Some(word),
        acks: session.get("callGo") == Some(&Value::Bool(true)),
        leave: ctx.leave.clone(),
    };
    let wait = Duration::from_secs(seconds) + CALL_MARGIN;
    // From here on the entry is the session's to write, unless it says that the call never reached it.
    call.ended = true;
    let got = ctx.link.call(&socket, &request, wait, options).await;
    match got.not_sent {
        Some(not_sent) => call.refuse(got.answer.text, &not_sent.short, Some(&not_sent.reason)),
        None => got.answer,
    }
}

// A tool of the live session's list: `mcp_call` with its target and its tool, the agent's arguments whole as the
// arguments, and the target's time limit.
async fn call_direct(name: &str, args: &Value, ctx: &CallContext<'_>) -> Result<Answer, String> {
    let unknown = answer(format!("unknown tool: {name}"), true);
    if !name.contains("__") {
        return Ok(unknown);
    }
    let Some((dir, session, tools)) = session_tools(ctx.kinds, ctx.env, None) else {
        return Ok(unknown);
    };
    let Some(item) = tools
        .iter()
        .find(|t| t.definition.get("name").is_some_and(|n| n == name))
    else {
        return Ok(unknown);
    };
    let mut routed = Object::new();
    routed.insert("target".into(), item.target.as_str().into());
    routed.insert("tool".into(), item.tool.as_str().into());
    routed.insert("arguments".into(), args.clone());
    routed.insert("timeout_seconds".into(), item.timeout_seconds.into());
    // A tool of a target that the caller does not see is an unknown tool; it goes through all the same, which refuses
    // it and writes that in the log.
    if !exposes_direct(ctx.only.as_ref(), item) {
        exec_tool(ROUTED_TOOL, &routed, &session, &dir, ctx).await?;
        return Ok(unknown);
    }
    if !args.is_object() {
        return Ok(answer("invalid arguments: expected an object", true));
    }
    exec_tool(ROUTED_TOOL, &routed, &session, &dir, ctx).await
}

// A call of the tool of an own kind, NAME_exec: the session that runs says whether it has the kind. A caller of expose
// that may see no target of it gets an unknown tool, as for a tool of an mcp target, so that the answer does not tell
// it that the kind exists; `exec_tool` writes the refusal in the log.
async fn call_own(
    name: &str,
    args: &Value,
    session: &Object,
    dir: &str,
    ctx: &CallContext<'_>,
) -> Result<Answer, String> {
    let unknown = answer(format!("unknown tool: {name}"), true);
    let kinds = kinds_of_session(ctx.kinds, &kinds_part(session));
    let Some(kind) = kinds.by_tool(name) else {
        return Ok(unknown);
    };
    if let Some(only) = &ctx.only {
        let key = kind.names().key;
        let mut seen = false;
        for target in list_of(session) {
            if target.is_null() {
                return Err(NULL_TARGET.to_owned());
            }
            let kind = field(target, "kind");
            if kind.is_some_and(|k| k == key) && exposes(Some(only), kind, field(target, "name")) {
                seen = true;
                break;
            }
        }
        if !seen {
            let empty = Object::new();
            let args = args.as_object().unwrap_or(&empty);
            exec_tool(name, args, session, dir, ctx).await?;
            return Ok(unknown);
        }
    }
    let Some(args) = args.as_object() else {
        return Ok(answer("invalid arguments: expected an object", true));
    };
    exec_tool(name, args, session, dir, ctx).await
}

async fn call(name: &str, args: &Value, ctx: &CallContext<'_>) -> Result<Answer, String> {
    let fixed = ctx.kinds.by_tool(name).is_some();
    let own = !fixed && own::own_name_of_tool(ctx.kinds, name).is_some();
    if name != LIST_TARGETS && !fixed && !own {
        return call_direct(name, args, ctx).await;
    }
    let Some((dir, session)) = session_of(ctx.env)? else {
        let text = match &ctx.view.gone {
            Some(gone) => gone.clone(),
            None => super::no_session_text(ctx.env)?,
        };
        return Ok(answer(text, name != LIST_TARGETS));
    };
    if name == LIST_TARGETS {
        return list_targets(&session, ctx).await;
    }
    if own {
        return call_own(name, args, &session, &dir, ctx).await;
    }
    let Some(args) = args.as_object() else {
        return Ok(answer("invalid arguments: expected an object", true));
    };
    exec_tool(name, args, &session, &dir, ctx).await
}

/// One call of a tool: the answer for the agent. It never fails.
pub async fn call_tool(name: &str, args: &Value, ctx: &CallContext<'_>) -> Answer {
    // Where a kind of the JavaScript throws, the answer says so and the server goes on.
    let done = contain_future(call(name, args, ctx)).await;
    done.unwrap_or_else(|| Err(UNCARRIED.to_owned()))
        .unwrap_or_else(|problem| answer(format!("internal error: {problem}"), true))
}
