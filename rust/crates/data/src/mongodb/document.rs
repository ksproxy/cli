//! The command document of the mongodb kind (src/kinds/mongodb/document.js): the strict reader, the closed things that
//! only a rule that names them opens, the words the rules see, the bounds set before a document is sent, and the
//! password parts of a connection string.

use ksp_base::allowlist::{AllowError, Refusal};
use ksp_base::text::clip;
use ksp_base::{Object, js};
use serde_json::{Value, json};

pub const MAX_DOCUMENT_BYTES: usize = 65536;
pub const MAX_DEPTH: usize = 20;
pub const RESULT_LIMIT: u64 = 100;

/// The commands that only read. explain is judged by the command inside it.
pub const READ_COMMANDS: [&str; 18] = [
    "find",
    "aggregate",
    "count",
    "distinct",
    "listCollections",
    "listIndexes",
    "listDatabases",
    "collStats",
    "dbStats",
    "serverStatus",
    "ping",
    "hello",
    "isMaster",
    "buildInfo",
    "connectionStatus",
    "hostInfo",
    "whatsmyuri",
    "explain",
];
/// The commands that change data.
pub const WRITE_COMMANDS: [&str; 8] = [
    "insert",
    "update",
    "delete",
    "findAndModify",
    "createIndexes",
    "dropIndexes",
    "create",
    "drop",
];
/// Refused unless the target sets "writes": true and a rule names the command word, compared without regard to case.
const NEVER_COMMANDS: &[&str] = &[
    "eval",
    "mapReduce",
    "mapreduce",
    "shutdown",
    "fsync",
    "replSetReconfig",
    "createUser",
    "updateUser",
    "dropUser",
    "dropAllUsersFromDatabase",
    "grantRolesToUser",
    "revokeRolesFromUser",
    "createRole",
    "updateRole",
    "dropRole",
    "dropAllRolesFromDatabase",
    "grantPrivilegesToRole",
    "revokePrivilegesFromRole",
    "setParameter",
    "getParameter",
    "setFeatureCompatibilityVersion",
    "dropDatabase",
    "killOp",
    "killSessions",
    "killAllSessions",
    "killCursors",
    "getMore",
    "logRotate",
    "compact",
    "repairDatabase",
    "copydb",
    "clone",
    "applyOps",
    "getLog",
    "getCmdLineOpts",
    "connPoolSync",
    "authenticate",
    "logout",
    "saslStart",
    "saslContinue",
];
const REPLICA_PREFIX: &str = "replset";

/// Keys refused at any depth, unless the rule that allows the command names each one with an ending +key:NAME.
pub const FORBIDDEN_KEYS: [&str; 7] = [
    "$where",
    "$function",
    "$accumulator",
    "$out",
    "$merge",
    "$code",
    "$scope",
];
pub const FORBIDDEN_STAGES: [&str; 4] = ["$currentOp", "$listSessions", "$listLocalSessions", "$changeStream"];
/// The keys of FORBIDDEN_KEYS that write to a collection.
pub const WRITING_KEYS: [&str; 2] = ["$out", "$merge"];
/// Stages that read collections other than the one the rules see.
pub const JOIN_STAGES: [&str; 3] = ["$lookup", "$graphLookup", "$unionWith"];
const VIEW_KEYS: [&str; 2] = ["viewOn", "pipeline"];
/// Top-level keys the client sets itself, with every top-level key that starts with $.
pub const PROTOCOL_KEYS: [&str; 4] = ["lsid", "txnNumber", "autocommit", "startTransaction"];
const TIMED_COMMANDS: [&str; 7] = [
    "find",
    "aggregate",
    "count",
    "distinct",
    "listCollections",
    "collStats",
    "dbStats",
];

const WRITES_NEEDED: &str = "set \"writes\": true on the target";
const JOINS_NEEDED: &str = "set \"joins\": true on the target";
const NOT_NAMED: &str = "no rule of this target names it";
const RESERVED_NAMES: [&str; 2] = ["constructor", "prototype"];
// The keys of a number in Extended JSON: getMore takes the id of a cursor as { $numberLong }.
const NUMBER_KEYS: [&str; 4] = ["$numberLong", "$numberInt", "$numberDouble", "$numberDecimal"];

fn refuse(message: impl Into<String>, short: &str) -> AllowError {
    AllowError::new(message, short)
}

/// A copy of a JSON value, keys in the same order, refusing a container deeper than MAX_DEPTH, a key named __proto__
/// and a key with a NUL.
fn copy_value(value: &Value, depth: usize) -> Result<Value, AllowError> {
    let deep = || {
        refuse(
            format!("the command nests deeper than {MAX_DEPTH} levels"),
            "nested too deep",
        )
    };
    match value {
        Value::Array(items) => {
            if depth > MAX_DEPTH {
                return Err(deep());
            }
            items
                .iter()
                .map(|item| copy_value(item, depth + 1))
                .collect::<Result<Vec<_>, _>>()
                .map(Value::from)
        }
        Value::Object(object) => {
            if depth > MAX_DEPTH {
                return Err(deep());
            }
            let mut out = Object::new();
            for (key, inner) in object {
                if key == "__proto__" {
                    return Err(refuse("the key __proto__ is not accepted", "bad key"));
                }
                if key.contains('\0') {
                    return Err(refuse("a key holds a NUL character", "bad key"));
                }
                out.insert(key.clone(), copy_value(inner, depth + 1)?);
            }
            Ok(out.into())
        }
        _ => Ok(value.clone()),
    }
}

fn is_command_name(name: &str) -> bool {
    name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The first key of a command document: its command name.
fn command_name(document: &Value) -> Result<&str, AllowError> {
    let Some(name) = document.as_object().and_then(|o| o.keys().next()) else {
        let message = "the command document is empty: its first key names the command";
        return Err(refuse(message, "empty command"));
    };
    if !is_command_name(name) {
        let message = "the command name must be a letter followed by up to 63 letters, digits and _";
        return Err(refuse(message, "bad command name"));
    }
    if RESERVED_NAMES.contains(&name.as_str()) {
        return Err(refuse(
            format!("the command name {name} is not accepted"),
            "bad command name",
        ));
    }
    Ok(name)
}

/// `^[^\s\p{Cc}]{1,255}$` with the flag u.
fn is_collection(value: &str) -> bool {
    (1..=255).contains(&value.chars().count()) && !value.chars().any(|c| js::is_space(c) || c.is_control())
}

/// A key that makes an object a value of its own type: one of Extended JSON other than those of a number, or _bsontype,
/// by which older drivers know such a value.
fn is_type_key(key: &str) -> bool {
    key == "_bsontype" || (key.starts_with('$') && !NUMBER_KEYS.contains(&key))
}

/// The words of one command: its name, and the collection when the name's value is a string. A value in Extended JSON
/// other than a number is refused.
fn words_of(document: &Value, name: &str) -> Result<Vec<String>, AllowError> {
    let value = document.get(name);
    let typed = value
        .and_then(Value::as_object)
        .is_some_and(|object| object.keys().any(|key| is_type_key(key)));
    if typed {
        let message = format!("the value of {name} must be the name of the collection as a text, or a number");
        return Err(refuse(message, "bad collection name"));
    }
    let Some(value) = value.and_then(Value::as_str) else {
        return Ok(vec![name.to_owned()]);
    };
    if !is_collection(value) {
        let message = "the collection name must be 1 to 255 characters without spaces or control characters";
        return Err(refuse(message, "bad collection name"));
    }
    Ok(vec![name.to_owned(), value.to_owned()])
}

/// `Object.keys(input)` of an argument object that is none.
fn first_extra_key(input: &Value) -> Result<Option<String>, AllowError> {
    let zero = |empty: bool| Ok((!empty).then(|| "0".to_owned()));
    match input {
        Value::Null => {
            let message = "Cannot convert undefined or null to object";
            Err(refuse(message, message))
        }
        Value::Object(object) => Ok(object.keys().find(|key| *key != "command").cloned()),
        Value::String(text) => zero(text.is_empty()),
        Value::Array(list) => zero(list.is_empty()),
        _ => Ok(None),
    }
}

/// The strict reader. `input` is the call: { command } and nothing else. Gives a copy of the document, which is what is
/// judged, bounded and sent.
pub fn read_command(input: &Value) -> Result<Value, AllowError> {
    if let Some(extra) = first_extra_key(input)? {
        let shown = js::stringify(&clip(&extra, 64).into());
        let message = format!("unknown argument {shown}: give target, command and timeout_seconds only");
        return Err(refuse(message, "unknown argument"));
    }
    let Some(command) = input.get("command").filter(|command| command.is_object()) else {
        let message = "command must be one JSON object in the database's command format, for example {\"find\": \"orders\", \"filter\": {\"status\": \"open\"}}";
        return Err(refuse(message, "not an object"));
    };
    let document = copy_value(command, 1)?;
    if js::stringify(&document).len() > MAX_DOCUMENT_BYTES {
        return Err(refuse("the command is larger than 64 KiB", "command too large"));
    }
    command_name(&document)?;
    Ok(document)
}

/// Every key of the list anywhere in a value, each once, in the order a walk of the value meets them.
fn keys_from(value: &Value, list: &[&str], found: &mut Vec<String>) {
    match value {
        Value::Array(items) => {
            for item in items {
                keys_from(item, list, found);
            }
        }
        Value::Object(object) => {
            for (key, inner) in object {
                if list.contains(&key.as_str()) && !found.contains(key) {
                    found.push(key.clone());
                }
                keys_from(inner, list, found);
            }
        }
        _ => {}
    }
}

fn keys_of(value: &Value, list: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    keys_from(value, list, &mut found);
    found
}

fn check_pipeline(pipeline: Option<&Value>) -> Result<(), AllowError> {
    let Some(stages) = pipeline.and_then(Value::as_array) else {
        return Err(refuse("aggregate needs a pipeline: a list of stages", "bad pipeline"));
    };
    if !stages
        .iter()
        .all(|stage| stage.as_object().is_some_and(|o| o.len() == 1))
    {
        let message = "each stage of the pipeline must be an object with exactly one key, the stage name";
        return Err(refuse(message, "bad pipeline"));
    }
    Ok(())
}

/// A top-level key the client sets itself: the database, the session or the transaction of the command.
fn check_protocol_keys(document: &Value) -> Result<(), AllowError> {
    let mut keys = document.as_object().into_iter().flatten().map(|(key, _)| key);
    let Some(key) = keys.find(|key| key.starts_with('$') || PROTOCOL_KEYS.contains(&key.as_str())) else {
        return Ok(());
    };
    let message = format!(
        "the key {key} is not allowed at the top of a command: the client sets the database, the session and the transaction"
    );
    Err(refuse(message, "protocol key"))
}

/// What the rules decide on, and what no rule opens of itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Judged {
    pub words: Vec<String>,
    /// The command that is judged: the one inside explain.
    pub name: String,
    /// Its place in the words.
    pub at: usize,
    /// The key of a view that create makes, else viewOn at any depth of a command on neither list.
    pub view: Option<String>,
    pub view_of_create: bool,
    pub write: bool,
    pub keys: Vec<String>,
    pub stages: Vec<String>,
    /// The first stage of JOIN_STAGES anywhere.
    pub join: Option<String>,
}

fn judge_one(document: &Value, inside_explain: bool) -> Result<Judged, AllowError> {
    let name = command_name(document)?;
    if name == "explain" {
        if inside_explain {
            return Err(refuse("explain may not hold another explain", "bad explain"));
        }
        let Some(explained) = document.get("explain").filter(|value| value.is_object()) else {
            let message = "explain must hold one command document, for example {\"explain\": {\"find\": \"orders\"}}";
            return Err(refuse(message, "bad explain"));
        };
        check_protocol_keys(document)?;
        let mut inner = judge_one(explained, true)?;
        inner.words.insert(0, "explain".to_owned());
        inner.at = 1;
        return Ok(inner);
    }
    check_protocol_keys(document)?;
    let words = words_of(document, name)?;
    if name == "aggregate" {
        check_pipeline(document.get("pipeline"))?;
    }
    // A later find on a view reads the collection it is made on, which the rules of the create never saw.
    let view = if js::lower(name) == "create" {
        VIEW_KEYS
            .iter()
            .find(|key| document.get(**key).is_some())
            .map(|key| (*key).to_owned())
    } else {
        None
    };
    Ok(Judged {
        words,
        name: name.to_owned(),
        view_of_create: view.is_some(),
        view,
        ..Judged::default()
    })
}

/// The reader's checks of the shape, which no rule opens, and what the rules decide on.
pub fn judge_command(document: &Value) -> Result<Judged, AllowError> {
    let mut judged = judge_one(document, false)?;
    let name = judged.name.as_str();
    judged.write = WRITE_COMMANDS.contains(&name);
    if judged.view.is_none() && !READ_COMMANDS.contains(&name) && !judged.write {
        judged.view = keys_of(document, &["viewOn"]).into_iter().next();
    }
    judged.keys = keys_of(document, &FORBIDDEN_KEYS);
    judged.stages = keys_of(document, &FORBIDDEN_STAGES);
    judged.join = keys_of(document, &JOIN_STAGES).into_iter().next();
    Ok(judged)
}

/// The refusal of a command by its name. `named`: whether the rule names the command word.
fn command_refusal(name: &str, named: bool, writes: bool) -> Option<Refusal> {
    let lower = js::lower(name);
    let is = |list: &[&str]| list.iter().any(|one| js::lower(one) == lower);
    let not_read = || {
        let reason = format!("the command {name} is not a read command, and this target does not allow writes");
        Refusal::new(reason, "not a read command")
    };
    if is(NEVER_COMMANDS) || lower.starts_with(REPLICA_PREFIX) {
        if !named {
            let need = if writes {
                ""
            } else {
                "it needs \"writes\": true on the target, and "
            };
            let reason = format!("the command {name} is not allowed here: {need}{NOT_NAMED}");
            return Some(Refusal::new(reason, "command never allowed"));
        }
        return (!writes).then(|| not_read().needs(WRITES_NEEDED));
    }
    if READ_COMMANDS.contains(&name) {
        return None;
    }
    if !writes {
        let lifted = is(&WRITE_COMMANDS) || named;
        return Some(if lifted {
            not_read().needs(WRITES_NEEDED)
        } else {
            not_read()
        });
    }
    if WRITE_COMMANDS.contains(&name) || named {
        return None;
    }
    let reason = format!(
        "the command {name} is neither a read command nor one of the commands that change data ({}), and {NOT_NAMED}",
        WRITE_COMMANDS.join(", ")
    );
    Some(Refusal::new(reason, "command not allowed"))
}

/// The closed things of a judged command that the matching rule does not open, as one refusal. `named`: one flag per
/// word, true when the rule names it. `endings`: the names of the rule's endings +key:NAME.
pub fn closed_refusal(
    judged: &Judged,
    writes: bool,
    joins: bool,
    named: &[bool],
    endings: &[String],
) -> Option<Refusal> {
    if let Some(key) = judged.keys.iter().find(|name| !endings.contains(name)) {
        let reason = format!(
            "the key {key} is not allowed here: it runs JavaScript on the server or writes to a collection, and {NOT_NAMED}"
        );
        return Some(Refusal::new(reason, "forbidden key"));
    }
    if let Some(stage) = judged.stages.iter().find(|name| !endings.contains(name)) {
        let reason = format!("the stage {stage} is not allowed here: {NOT_NAMED}");
        return Some(Refusal::new(reason, "forbidden stage"));
    }
    if let Some(command) = command_refusal(&judged.name, named.get(judged.at) == Some(&true), writes) {
        return Some(command);
    }
    let writing = judged.keys.iter().find(|name| WRITING_KEYS.contains(&name.as_str()));
    if let Some(writing) = writing
        && !writes
    {
        let reason = format!("the key {writing} writes to a collection, and this target does not allow writes");
        return Some(Refusal::new(reason, "forbidden key").needs(WRITES_NEEDED));
    }
    if let Some(view) = &judged.view
        && !joins
    {
        let of = if judged.view_of_create { " of create" } else { "" };
        let reason = format!(
            "the key {view}{of} makes a view that reads another collection than the one the rules see, and this target does not set \"joins\": true"
        );
        return Some(Refusal::new(reason, "view refused").needs(JOINS_NEEDED));
    }
    if let Some(join) = &judged.join
        && !joins
    {
        let reason = format!(
            "the stage {join} reads collections other than the one the rules see, and this target does not set \"joins\": true"
        );
        return Some(Refusal::new(reason, "join stage").needs(JOINS_NEEDED));
    }
    None
}

/// `Number.isInteger(value) && value >= 1 && value <= most`.
fn own_limit(value: Option<&Value>, most: u64) -> bool {
    let number = value.and_then(Value::as_f64);
    number.is_some_and(|n| n.fract() == 0.0 && n >= 1.0 && n <= most as f64)
}

/// The bounds, set on the judged copy after the decision: find returns one batch of at most RESULT_LIMIT documents,
/// aggregate its first batch, getMore a batch, and the timed commands stop on the server just before the call's time
/// limit. The command inside explain is bounded the same way.
pub fn bound_command(document: &mut Value, timeout_ms: u64) {
    let Some(object) = document.as_object_mut() else { return };
    let name = object.keys().next().cloned().unwrap_or_default();
    if name == "explain"
        && let Some(explained) = object.get_mut("explain")
    {
        bound_command(explained, timeout_ms);
    }
    if name == "find" {
        let own = object
            .get("limit")
            .filter(|v| own_limit(Some(v), RESULT_LIMIT))
            .cloned();
        let limit = own.unwrap_or_else(|| RESULT_LIMIT.into());
        object.insert("limit".into(), limit.clone());
        object.insert("batchSize".into(), limit);
        object.insert("singleBatch".into(), true.into());
    }
    if name == "aggregate" {
        object.insert("cursor".into(), json!({ "batchSize": RESULT_LIMIT }));
    }
    if name == "getMore" && !own_limit(object.get("batchSize"), RESULT_LIMIT) {
        object.insert("batchSize".into(), RESULT_LIMIT.into());
    }
    if TIMED_COMMANDS.contains(&name.as_str()) {
        let most = timeout_ms.saturating_sub(1000).max(1);
        if !own_limit(object.get("maxTimeMS"), most - 1) {
            object.insert("maxTimeMS".into(), most.into());
        }
    }
}

fn hex_digit(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16).and_then(|d| u8::try_from(d).ok())
}

/// The bytes of a text with its `%XX` escapes read; None stands for an escape that is none, when `strict`.
fn percent_bytes(text: &[u8], strict: bool) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len());
    let mut at = 0;
    while let Some(&byte) = text.get(at) {
        at += 1;
        if byte != b'%' {
            out.push(byte);
            continue;
        }
        let high = text.get(at).copied().and_then(hex_digit);
        let low = text.get(at + 1).copied().and_then(hex_digit);
        match high.zip(low) {
            Some((high, low)) => {
                out.push(high * 16 + low);
                at += 2;
            }
            None if strict => return None,
            None => out.push(b'%'),
        }
    }
    Some(out)
}

/// A value as written and percent-decoded as `decodeURIComponent`; twice as written when the decoding fails.
fn both_forms(raw: &str) -> [String; 2] {
    let decoded = percent_bytes(raw.as_bytes(), true).and_then(|bytes| String::from_utf8(bytes).ok());
    [raw.to_owned(), decoded.unwrap_or_else(|| raw.to_owned())]
}

fn starts_ignoring_case(text: &[u8], start: &str) -> bool {
    text.get(..start.len())
        .is_some_and(|t| t.eq_ignore_ascii_case(start.as_bytes()))
}

fn ends_ignoring_case(text: &str, end: &str) -> bool {
    let bytes = text.as_bytes();
    let tail = bytes.len().checked_sub(end.len()).and_then(|at| bytes.get(at..));
    tail.is_some_and(|tail| tail.eq_ignore_ascii_case(end.as_bytes()))
}

/// `raw.split(/,|%2C/i)`.
fn split_properties(raw: &str) -> Vec<&str> {
    let bytes = raw.as_bytes();
    let mut entries = Vec::new();
    let (mut from, mut at) = (0, 0);
    while at < bytes.len() {
        let length = if bytes.get(at) == Some(&b',') {
            1
        } else if bytes.get(at..).is_some_and(|rest| starts_ignoring_case(rest, "%2C")) {
            3
        } else {
            0
        };
        if length == 0 {
            at += 1;
            continue;
        }
        entries.push(raw.get(from..at).unwrap_or_default());
        at += length;
        from = at;
    }
    entries.push(raw.get(from..).unwrap_or_default());
    entries
}

/// The values of the entries of an authMechanismProperties option, NAME:VALUE separated by commas, whose name ends in
/// TOKEN or PASSWORD in any case.
fn secret_properties(raw: &str) -> Vec<&str> {
    let value = |entry: &'_ str| {
        let bytes = entry.as_bytes();
        let colon = (0..bytes.len()).find_map(|at| {
            if bytes.get(at) == Some(&b':') {
                return Some((at, 1));
            }
            bytes
                .get(at..)
                .is_some_and(|rest| starts_ignoring_case(rest, "%3A"))
                .then_some((at, 3))
        });
        let (at, length) = colon?;
        let name = entry.get(..at)?;
        let secret = ends_ignoring_case(name, "token") || ends_ignoring_case(name, "password");
        secret.then_some(at + length)
    };
    split_properties(raw)
        .into_iter()
        .filter_map(|entry| entry.get(value(entry)?..))
        .collect()
}

/// The matches of `[?&]...` in a connection string: `find` gives, for the text after the "?" or "&", the value that
/// matched and how much of the text the match took.
fn options_of<'a>(uri: &'a str, find: impl Fn(&'a str) -> Option<(&'a str, usize)>) -> Vec<&'a str> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(next) = uri.get(at..).and_then(|rest| rest.find(['?', '&'])) {
        let after = at + next + 1;
        match uri.get(after..).and_then(&find) {
            Some((value, length)) => {
                found.push(value);
                at = after + length;
            }
            None => at = after,
        }
    }
    found
}

/// The value from `start` up to the next "&" or "#", and where it ends.
fn option_value(text: &str, start: usize) -> Option<(&str, usize)> {
    let rest = text.get(start..)?;
    let length = rest.find(['&', '#']).unwrap_or(rest.len());
    Some((rest.get(..length)?, start + length))
}

/// `([^=&#]*password)=([^&#]*)`
fn password_option(text: &str) -> Option<(&str, usize)> {
    let end = text.find(['=', '&', '#'])?;
    let named = text.get(end..)?.starts_with('=') && ends_ignoring_case(text.get(..end)?, "password");
    if !named {
        return None;
    }
    option_value(text, end + 1)
}

/// `authMechanismProperties=([^&#]*)`
fn mechanism_option(text: &str) -> Option<(&str, usize)> {
    let name = "authMechanismProperties=";
    if !starts_ignoring_case(text.as_bytes(), name) {
        return None;
    }
    option_value(text, name.len())
}

/// The pieces of a connection string, as text.
#[derive(Clone, PartialEq, Eq)]
pub struct Pieces<'a> {
    pub scheme: &'a str,
    /// The user information with its "@", or "".
    pub auth: &'a str,
    pub hosts: &'a str,
    pub path: &'a str,
    /// The text between "?" and "#", or None without a "?".
    pub query: Option<&'a str>,
    /// The text from "#", or "".
    pub fragment: &'a str,
}

/// After the scheme, the host part runs to the first "?" or "#"; the user information is the host part before its last
/// "@", so a raw "/" in the password is kept; the host list runs from that "@" to the first "/", and the path from that
/// "/". Joined again in this order they give the string back unchanged. None without a scheme.
pub fn uri_pieces(uri: &str) -> Option<Pieces<'_>> {
    let slash = uri.find('/')?;
    let named = slash >= 2 && uri.get(..slash)?.ends_with(':') && uri.get(slash..)?.starts_with("//");
    if !named {
        return None;
    }
    let (scheme, rest) = uri.split_at_checked(slash + 2)?;
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    let (host_part, tail) = rest.split_at_checked(end)?;
    let at = host_part.rfind('@').map_or(0, |at| at + 1);
    let (auth, after) = host_part.split_at_checked(at)?;
    let (hosts, path) = after.split_at_checked(after.find('/').unwrap_or(after.len()))?;
    let (before, fragment) = tail.split_at_checked(tail.find('#').unwrap_or(tail.len()))?;
    Some(Pieces {
        scheme,
        auth,
        hosts,
        path,
        query: before.strip_prefix('?'),
        fragment,
    })
}

/// The name of each option of a query as the driver reads it (URLSearchParams: a leading "?" is dropped, + is a space,
/// percent-decoded, a bad escape kept as written), lower-cased as the driver compares names.
fn option_names(query: &str) -> Vec<String> {
    let query = query.strip_prefix('?').unwrap_or(query);
    query
        .split('&')
        .filter(|piece| !piece.is_empty())
        .map(|piece| {
            let name = piece.split('=').next().unwrap_or_default().replace('+', " ");
            let bytes = percent_bytes(name.as_bytes(), false).unwrap_or_default();
            js::lower(&String::from_utf8_lossy(&bytes))
        })
        .collect()
}

pub const MONGO_PORT: u16 = 27017;
/// How long mongosh waits for the server through a tunnel, in milliseconds: the driver's own default.
pub const TUNNEL_SELECTION_MS: u32 = 30000;

const REFUSE_SRV: &str =
    "a mongodb+srv:// connection string cannot be used through a tunnel: the driver finds its hosts in DNS";
const REFUSE_AT: &str =
    "the connection string has an @ that is not percent-encoded (%40) other than the one before its host";
const REFUSE_SLASH: &str =
    "the user name or the password of the connection string has a / that is not percent-encoded (%2F)";
const REFUSE_NO_HOST: &str = "the connection string names no host";
const REFUSE_SEVERAL: &str = "the connection string names several hosts; a tunnel reaches one";
const REFUSE_SOCKET: &str = "the host of the connection string is a socket file or is percent-encoded";
const REFUSE_TLS: &str = "the connection string has a TLS option (tls, ssl, or a name that starts with tls or ssl): through a tunnel the driver cannot check the certificate against the real host";
const REFUSE_BALANCED: &str =
    "the connection string has the option loadBalanced, which cannot be used through a tunnel";
const REFUSE_PROXY: &str = "the connection string has a proxy option (a name that starts with proxy), which would send the connection past the tunnel";

/// The address of the service through a tunnel: the one host of the connection string, with port 27017 when it names
/// none. The error is a fixed text that holds no part of the string.
pub fn service_address(uri: &str) -> Result<String, &'static str> {
    if uri.starts_with("mongodb+srv://") {
        return Err(REFUSE_SRV);
    }
    let Some(pieces) = uri_pieces(uri) else {
        return Err(REFUSE_NO_HOST);
    };
    if uri.matches('@').count() > usize::from(!pieces.auth.is_empty()) {
        return Err(REFUSE_AT);
    }
    if pieces.auth.contains('/') {
        return Err(REFUSE_SLASH);
    }
    let hosts = pieces.hosts;
    if hosts.is_empty() {
        return Err(REFUSE_NO_HOST);
    }
    if hosts.contains(',') {
        return Err(REFUSE_SEVERAL);
    }
    if hosts.contains('%') || js::lower(hosts).ends_with(".sock") {
        return Err(REFUSE_SOCKET);
    }
    let names = pieces.query.map(option_names).unwrap_or_default();
    if names
        .iter()
        .any(|name| name.starts_with("tls") || name.starts_with("ssl"))
    {
        return Err(REFUSE_TLS);
    }
    if names.iter().any(|name| name == "loadbalanced") {
        return Err(REFUSE_BALANCED);
    }
    if names.iter().any(|name| name.starts_with("proxy")) {
        return Err(REFUSE_PROXY);
    }
    let close = if hosts.starts_with('[') {
        hosts.find(']').map_or(0, |at| at + 1)
    } else {
        0
    };
    if hosts.get(close..).is_some_and(|rest| rest.contains(':')) {
        return Ok(hosts.to_owned());
    }
    Ok(format!("{hosts}:{MONGO_PORT}"))
}

/// The connection string that mongosh gets through a tunnel, made as text: the host list replaced by `address`, every
/// directConnection option taken out and directConnection=true added as the last option. None without a scheme.
pub fn through_tunnel(uri: &str, address: &str) -> Option<String> {
    let pieces = uri_pieces(uri)?;
    let name = |piece: &str| option_names(piece).into_iter().next().unwrap_or_default();
    let mut kept: Vec<String> = pieces
        .query
        .into_iter()
        .flat_map(|query| query.split('&'))
        .filter(|piece| !piece.is_empty() && name(piece) != "directconnection")
        .map(str::to_owned)
        .collect();
    // mongosh would wait only 2 s for a string whose host is 127.0.0.1.
    if !kept.iter().any(|piece| name(piece) == "serverselectiontimeoutms") {
        kept.push(format!("serverSelectionTimeoutMS={TUNNEL_SELECTION_MS}"));
    }
    kept.push("directConnection=true".to_owned());
    let Pieces {
        scheme,
        auth,
        path,
        fragment,
        ..
    } = pieces;
    let path = if path.is_empty() { "/" } else { path };
    Some(format!("{scheme}{auth}{address}{path}?{}{fragment}", kept.join("&")))
}

/// The secrets of a connection string, each as written and percent-decoded: the password of the user information, the
/// value of every option whose name ends in password, and the secret entries of authMechanismProperties.
pub fn password_parts(uri: &str) -> Vec<String> {
    let Some(pieces) = uri_pieces(uri) else {
        return Vec::new();
    };
    let user_info = pieces.auth.strip_suffix('@').unwrap_or_default();
    let password = user_info.split_once(':').map_or("", |(_, password)| password);
    let mut found = vec![password];
    found.extend(options_of(uri, password_option));
    found.extend(
        options_of(uri, mechanism_option)
            .into_iter()
            .flat_map(secret_properties),
    );
    found
        .into_iter()
        .filter(|value| !value.is_empty())
        .flat_map(both_forms)
        .collect()
}
