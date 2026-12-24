//! src/tools.js: the tools of the agent. What is listed, `list_targets`, the call that `ksproxy mcp` runs itself, the
//! brokered call that `ksproxy start` carries out, and what of the output the agent gets.

use crate::expose::Only;
use crate::session_tools::{SessionTool, read_session_tools};
use ksp_base::traits::{Kind, Kinds};
use ksp_base::{Env, Object, audit, js, own, paths, session};
use serde_json::{Value, json};

mod brokered;
mod call;
mod contain;
mod output;
mod scrub;

pub(crate) use call::UNCARRIED;
pub(crate) use contain::{contain, contain_future};

pub use brokered::{
    BrokerContext, OpenState, OpenTarget, Review, Running, TunnelControl, answer_call, hold_tunnel, keep_tunnel,
    tunnel_control,
};
pub(crate) use call::join_all;
pub use call::{CallContext, KeyFile, View, call_tool, listed_targets, target_state};
pub use scrub::{drop_cut_folder, scrub_output};

/// The reason of the refusal of a call to a target that the owner is connecting again with `ksproxy reconnect`.
pub const CONNECTING_WHY: &str = "this target is being connected again by the owner; try again in a moment";

const LIST_TARGETS: &str = "list_targets";

// The fixed tool that a tool of the session is routed to: the unlisted tool of the mcp kind.
const ROUTED_TOOL: &str = "mcp_call";

/// Where a line that `ksproxy mcp` writes for the owner goes (its standard error).
pub type Stderr<'a> = dyn Fn(&str) + Send + Sync + 'a;

/// `kindsOfSession`: the kinds of ksproxy among `kinds`, then the own ones that the session file names. They are for
/// names, texts and rules only. `kinds` may hold own ones already, as those of `ksproxy start` do.
pub(crate) fn kinds_of_session(kinds: &Kinds, session: &Value) -> Kinds {
    let of_ksproxy = kinds.0.iter().filter(|kind| kind.base_key() == kind.names().key);
    own::kinds_of_session(&Kinds(of_ksproxy.cloned().collect()), session)
}

/// The answer of every tool while the session of this project is not live.
pub fn no_session_text(env: &Env) -> Result<String, String> {
    let start = paths::start_command(env)?;
    Ok(format!(
        "No active session. Ask the user to run `{start}` in their terminal."
    ))
}

fn list_targets_definition() -> Value {
    json!({
        "name": LIST_TARGETS,
        "description": "List the ssh servers, Kubernetes clusters, local folders and service targets (databases, queues and HTTP APIs) the user has opened, with their state and the commands allowed on each.",
        "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
    })
}

// Whether a caller sees a target: `only` of a caller of `ksproxy expose` gives what it sees, None is everything. A kind
// or a name that is no text is given as "", which no entry of a list names.
//
// A target that a caller does not see does not exist for it: it is in no tool list and no `list_targets`, and a call to
// it is answered as one to an unknown name. It is asked where those are made and nowhere else: the session is never
// copied with fewer targets, as the scrub of an answer and the PATH of a local target need all of them.
fn exposes(only: Option<&Only>, kind: Option<&Value>, name: Option<&Value>) -> bool {
    let text = |value: Option<&Value>| value.and_then(Value::as_str).unwrap_or_default().to_owned();
    only.is_none_or(|only| only(&text(kind), &text(name)))
}

/// The tools to list. `inventory` None: it could not be read, and the tool of every kind is listed. `direct`: the
/// tools of the live session, listed after those. With `only`, the tool of a kind is listed when the caller sees a
/// target of that kind in the inventory, and none when there is no inventory.
pub fn tool_definitions(
    kinds: &Kinds,
    inventory: Option<&Value>,
    direct: &[SessionTool],
    only: Option<&Only>,
) -> Vec<Value> {
    let listed = |kind: &dyn Kind| {
        if !kind.listed() {
            return false;
        }
        let key = kind.names().key;
        let targets = inventory
            .and_then(|inventory| inventory.get(key))
            .and_then(Value::as_array);
        if let Some(only) = only {
            let key = Value::from(key);
            let mut targets = targets.into_iter().flatten();
            return targets.any(|target| exposes(Some(only), Some(&key), target.get("name")));
        }
        !kind.brokered() || inventory.is_none() || targets.is_some_and(|targets| !targets.is_empty())
    };
    let kinds = kinds.iter().filter(|kind| listed(*kind)).map(Kind::definition);
    let direct = direct.iter().map(|item| item.definition.clone());
    std::iter::once(list_targets_definition())
        .chain(kinds)
        .chain(direct)
        .collect()
}

// The live session of `env`, when its `targets` is a list, with its folder.
fn session_of(env: &Env) -> Result<Option<(String, Object)>, String> {
    let dir = paths::session_dir(env)?;
    let found = session::live_session(&dir, session::is_live);
    let found = match found {
        Some(Value::Object(found)) if found.get("targets").is_some_and(Value::is_array) => Some((dir, found)),
        _ => None,
    };
    Ok(found)
}

// The live session with the tools its MCP servers give the agent, less any whose name is that of a fixed tool or
// comes more than once, and with `only` those of an mcp target that the caller does not see. Anything wrong gives no
// tools.
fn session_tools(kinds: &Kinds, env: &Env, only: Option<&Only>) -> Option<(String, Object, Vec<SessionTool>)> {
    let (dir, session) = session_of(env).ok()??;
    let read = read_session_tools(&dir, &Value::Object(session.clone()));
    let name = |item: &SessionTool| item.definition.get("name").and_then(Value::as_str).map(str::to_owned);
    let mut count = std::collections::HashMap::new();
    for item in &read {
        *count.entry(name(item)).or_insert(0u32) += 1;
    }
    let fixed = |name: &str| name == LIST_TARGETS || kinds.iter().any(|kind| kind.tool().name == name);
    let tools = read
        .into_iter()
        .filter(|item| name(item).is_some_and(|n| !fixed(&n) && count.get(&Some(n)) == Some(&1)))
        .filter(|item| exposes_direct(only, item))
        .collect();
    Some((dir, session, tools))
}

fn exposes_direct(only: Option<&Only>, item: &SessionTool) -> bool {
    exposes(only, Some(&"mcp".into()), Some(&item.target.as_str().into()))
}

/// The tools that the live session of `env` gives the agent directly.
pub fn direct_tools(kinds: &Kinds, env: &Env, only: Option<&Only>) -> Vec<SessionTool> {
    session_tools(kinds, env, only)
        .map(|(_, _, tools)| tools)
        .unwrap_or_default()
}

const MAX_REVIEW_WORDS: usize = 64;
const MAX_REVIEW_WORD: usize = 200;

// A character that would let a word be read as something else: /[\s"\u0000-\u001f\u007f-\u009f]/.
fn loose(c: char) -> bool {
    js::is_space(c) || c == '"' || c <= '\u{1f}' || ('\u{7f}'..='\u{9f}').contains(&c)
}

/// None when the words may be shown to the reviewer as they are, else why not.
pub fn review_words_problem(kind: &dyn Kind, argv: &[String]) -> Option<String> {
    if argv.len() > MAX_REVIEW_WORDS {
        return Some(format!("the command has more than {MAX_REVIEW_WORDS} words"));
    }
    if argv.iter().any(|w| js::len(w) > MAX_REVIEW_WORD) {
        return Some(format!("a word is longer than {MAX_REVIEW_WORD} characters"));
    }
    if argv.iter().any(|w| w.chars().any(loose)) {
        return Some("a word contains a space, a control character or a double quote".to_owned());
    }
    kind.words_not_for_review(argv)
}

/// Where a refused call on a target with review goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewRoute {
    /// The words are sent to the reviewer.
    Argv(Vec<String>),
    /// Why they are not.
    Note(String),
}

/// None when review does not apply.
pub fn review_route(
    kind: &dyn Kind,
    allowed: bool,
    unmatched: bool,
    not_reviewed: Option<&str>,
    argv: Option<&[String]>,
    review_on: bool,
) -> Option<ReviewRoute> {
    if !review_on || allowed || !unmatched {
        return None;
    }
    let note = |why: &str| Some(ReviewRoute::Note(format!("It was not sent to the reviewer: {why}.")));
    if let Some(why) = not_reviewed {
        return note(why);
    }
    let argv = argv?;
    if let Some(why) = review_words_problem(kind, argv).or_else(|| kind.not_for_review(argv)) {
        return note(&why);
    }
    Some(ReviewRoute::Argv(argv.to_vec()))
}

// `String(value)`, and None where JavaScript throws: an object with a `toString` of its own that is no function.
pub(crate) fn js_string(value: &Value) -> Option<String> {
    fn throws(value: &Value) -> bool {
        match value {
            Value::Object(object) => object.contains_key("toString"),
            Value::Array(items) => items.iter().any(throws),
            _ => false,
        }
    }
    (!throws(value)).then(|| js::to_text(value))
}

fn write_audit(env: &Env, entry: &Object, stderr: &Stderr<'_>) {
    let written = paths::audit_log_path(env).and_then(|file| audit::append_audit(&file, entry));
    if let Err(problem) = written {
        stderr(&format!("ksproxy: could not write audit log: {problem}\n"));
    }
}
