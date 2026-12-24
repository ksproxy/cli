//! The mongodb kind (src/kinds/mongodb/index.js): a database reached with mongosh inside ksproxy start, which holds the
//! connection string. The agent's document is data: mongosh runs only the fixed script.

use super::document::{
    FORBIDDEN_KEYS, FORBIDDEN_STAGES, JOIN_STAGES, Judged, PROTOCOL_KEYS, RESULT_LIMIT, WRITE_COMMANDS, WRITING_KEYS,
    bound_command, closed_refusal, judge_command, password_parts, read_command, service_address, through_tunnel,
};
use super::script::CLIENT_ARGS;
use ksp_base::allowlist::{
    Allow, AllowError, Decision, Refusal, allow_warnings, decide_named_with, describe_allow, field_warnings,
    is_regex_rule, match_named, reader_trace, trace_when_marking, validate_rule,
};
use ksp_base::block::{block_refusal, block_warnings_with, describe_block, read_block};
use ksp_base::checks::{self, Checked, InventoryError};
use ksp_base::command::{Client, Output, resolve_program, run_client};
use ksp_base::doctor::{DOCTOR_MAX_BYTES, client_verdict, hidden_of, shown};
use ksp_base::http::hide::hide_secrets;
use ksp_base::text::clip;
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Checkup, Decided, Detail, Kind, Names, OpenCtx, OpenFailed, Opened, Performed, RecordCtx,
    Secrets, Stop, Tool, Tunnel, TunnelWay, ValidateCtx,
};
use ksp_base::{Env, Object, js, paths, shared};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const MONGODB_KEYS: [&str; 9] = [
    "name",
    "uriEnv",
    "database",
    "writes",
    "joins",
    "description",
    "allow",
    "block",
    "review",
];
const MAX_DATABASE: usize = 63;
const URI_SCHEMES: [&str; 2] = ["mongodb://", "mongodb+srv://"];
const WRITE_NOT_REVIEWED: &str = "a command outside the read list runs only when a rule allows it";
const JOIN_NOT_REVIEWED: &str =
    "it reads other collections through $lookup, $graphLookup or $unionWith, which the reviewer cannot see";
/// The ending of a rule that names a key or a stage of the document: +key:NAME.
const ENDING: &str = "+key:";
const WRITES_NEEDED: &str = "set \"writes\": true on the target";
const ENDING_EXAMPLE: &str = "for example \"aggregate orders +key:$out\"";
/// How long open waits for the answer to its one question, buildInfo.
const ASK: Duration = Duration::from_millis(5000);
const FERRET_NOTE: &str = "this server is FerretDB, which does not enforce the roles of its users: it does not hold read-only, and the rules of ksproxy are the only guard of this target";
const FERRET_KEY: &str = "ferretdb";
/// The read commands that read data or collections, and so go by the read preference of the connection string.
const DATA_READS: [&str; 8] = [
    "find",
    "aggregate",
    "count",
    "distinct",
    "listCollections",
    "listIndexes",
    "collStats",
    "dbStats",
];

static NAMES: Names = Names {
    key: "mongodb",
    flag: Some("mongo"),
    label: "mgo",
    word: "mongodb",
    noun: "mongodb target",
    count_noun: "mongodb target(s)",
};

static TOOL: Tool = Tool {
    name: "mongodb_command",
    name_key: "target",
    detail_key: "request",
    detail: Detail::Object,
};

fn check_database(value: Option<&Value>, place: &str) -> Checked<String> {
    let bad = |c: char| "/\\. \"$*<>:|?".contains(c) || c.is_control();
    let fits = |v: &&str| !v.is_empty() && v.chars().count() <= MAX_DATABASE && !v.contains(bad);
    match value.and_then(Value::as_str).filter(fits) {
        Some(value) => Ok(value.to_owned()),
        None => Err(InventoryError(format!(
            "{place}: database: must be 1 to {MAX_DATABASE} characters without / \\ . \" $ * < > : | ?, spaces or control characters"
        ))),
    }
}

/// writes and joins: false when absent.
fn check_flag(value: Option<&Value>, place: &str, key: &str) -> Checked<bool> {
    match value {
        None => Ok(false),
        Some(value) => value
            .as_bool()
            .ok_or_else(|| InventoryError(format!("{place}: {key}: must be true or false"))),
    }
}

fn split_words(rule: &str) -> Vec<&str> {
    js::split_space(js::trim(rule))
}

fn is_pattern_start(rule: &str) -> bool {
    js::trim(rule).starts_with("regex(")
}

/// A rule without its endings, which the match sees, and the NAMEs of its endings +key:NAME. A rule that starts with
/// regex( has no endings: it is all words.
fn rule_endings(rule: &str) -> (String, Vec<String>) {
    if !is_pattern_start(rule) {
        let tokens = split_words(rule);
        if let Some(first) = tokens.iter().position(|token| token.starts_with(ENDING)) {
            let (words, endings) = tokens.split_at(first);
            let names = endings.iter().map(|token| js::slice(token, ENDING.len() as i64, None));
            return (words.join(" "), names.collect());
        }
    }
    (rule.to_owned(), Vec::new())
}

/// What is wrong with the endings of a word rule.
fn ending_problem(rule: &str) -> Option<String> {
    let (words, endings) = rule_endings(rule);
    let tokens = split_words(rule);
    let misspelt = tokens
        .iter()
        .find(|t| js::lower(t).starts_with(ENDING) && !t.starts_with(ENDING));
    if let Some(misspelt) = misspelt
        && !is_pattern_start(rule)
    {
        return Some(format!("an ending is written +key:NAME, not {misspelt}"));
    }
    if endings.is_empty() {
        return None;
    }
    let tail = tokens
        .get(tokens.len().saturating_sub(endings.len())..)
        .unwrap_or_default();
    if words.is_empty() || tail.iter().any(|token| !token.starts_with(ENDING)) {
        return Some(format!(
            "an ending +key:NAME must come after the words of the rule, {ENDING_EXAMPLE}"
        ));
    }
    if endings.iter().any(String::is_empty) {
        return Some(format!("an ending +key:NAME needs a key name, {ENDING_EXAMPLE}"));
    }
    if let Some(join) = endings.iter().find(|name| JOIN_STAGES.contains(&name.as_str())) {
        return Some(format!(
            "the stage {join} is opened by the field \"joins\": true of the target, not by an ending +key:NAME"
        ));
    }
    let names: Vec<&str> = FORBIDDEN_KEYS.into_iter().chain(FORBIDDEN_STAGES).collect();
    if let Some(unknown) = endings.iter().find(|name| !names.contains(&name.as_str())) {
        return Some(format!(
            "the NAME of an ending +key:NAME must be one of {}, written exactly; not {unknown}",
            names.join(", ")
        ));
    }
    let mut each = endings.iter().enumerate();
    let (_, twice) = each.find(|(i, name)| endings.iter().position(|one| one == *name) != Some(*i))?;
    Some(format!(
        "the ending +key:{twice} is written twice; write each +key:NAME once"
    ))
}

/// allow: not "any"; each rule with right endings, and its words a rule as every allow rule is.
fn check_mongo_allow(entry: &Object, place: &str) -> Checked<Vec<String>> {
    if entry.get("allow").and_then(Value::as_str) == Some("any") {
        return Err(InventoryError(format!(
            "{place}: allow: \"any\" is not supported for mongodb targets; list the commands"
        )));
    }
    let Some(rules) = entry.get("allow").and_then(Value::as_array) else {
        checks::check_allow(entry, place, false, false)?;
        return Ok(Vec::new());
    };
    let checked = rules.iter().enumerate().map(|(i, rule)| {
        let fail = |why: String| InventoryError(format!("{place}: allow[{i}]: {why}"));
        let rule = rule.as_str().ok_or_else(|| fail("rule must be a string".to_owned()))?;
        if let Some(problem) = ending_problem(rule) {
            return Err(fail(problem));
        }
        validate_rule(&rule_endings(rule).0).map_err(fail)?;
        Ok(rule.to_owned())
    });
    checked.collect()
}

fn starts_ending(word: &str) -> bool {
    js::lower(word).starts_with(ENDING)
}

/// block: the rules as every block rule is, and no word rule with an ending: an ending is part of a rule, never of the
/// words of a command.
fn check_mongo_block(entry: &Object, place: &str) -> Checked<Vec<String>> {
    let block = checks::check_block(entry, place)?;
    let ending = |rule: &String| !is_regex_rule(rule) && split_words(rule).into_iter().any(starts_ending);
    if let Some(i) = block.iter().position(ending) {
        return Err(InventoryError(format!(
            "{place}: block[{i}]: a block rule takes no ending: it blocks the command whatever comes with it"
        )));
    }
    Ok(block)
}

/// The warning of a block rule that is a regex rule looking for +key:.
fn key_warning(i: usize, rule: &str) -> Option<String> {
    let lower = rule.to_ascii_lowercase();
    let looks = lower.contains("\\+key:") || lower.contains("[+]key:");
    (is_regex_rule(rule) && looks).then(|| {
        format!(
            "block[{i}]: this pattern looks for +key, which is part of a rule and never of the words of a command; the part that looks for +key: matches only a collection whose name holds it"
        )
    })
}

/// `matchNamed` of the words of the rule, without its endings, for one way of matching.
fn match_mongo(args: &[String], rule: &str, way: usize) -> Option<Vec<bool>> {
    match_named(args, &rule_endings(rule).0, way)
}

fn truthy(target: &Object, key: &str) -> bool {
    target.get(key).is_some_and(js::is_truthy)
}

/// The refusal of the judged command under one rule; no rule names nothing.
fn refusal_under(judged: &Judged, target: &Object, named: &[bool], rule: Option<&str>) -> Option<Refusal> {
    let endings = rule.map(|rule| rule_endings(rule).1).unwrap_or_default();
    let joins = target.get("joins") == Some(&Value::Bool(true));
    closed_refusal(judged, truthy(target, "writes"), joins, named, &endings)
}

/// The variable of the connection string, as a text names it.
fn uri_env(target: &Object) -> String {
    target.get("uriEnv").map_or_else(|| "undefined".to_owned(), js::to_text)
}

/// The connection string as start read it: a mongodb:// or mongodb+srv:// string without control characters. The
/// message names the variable, never the value.
fn uri_problem(target: &Object, secrets: &Env) -> Option<String> {
    let name = uri_env(target);
    let value = secrets.get(&name);
    let good = value.is_some_and(|value| {
        URI_SCHEMES.iter().any(|scheme| value.starts_with(scheme)) && !value.contains(char::is_control)
    });
    (!good).then(|| format!("{name} does not hold a connection string that starts with mongodb:// or mongodb+srv://"))
}

fn secret_uri<'a>(target: &Object, secrets: &'a Env) -> Option<&'a str> {
    secrets.get(&uri_env(target)).map(String::as_str)
}

/// The passwords inside the connection string, and each of them and the whole string as the reply shows a value: the
/// fixed script prints extended JSON.
fn forms_of(target: &Object, secrets: &Env) -> Vec<String> {
    let Some(uri) = secret_uri(target, secrets) else {
        return Vec::new();
    };
    let mut parts = password_parts(uri);
    let values: Vec<&str> = std::iter::once(uri).chain(parts.iter().map(String::as_str)).collect();
    let json = shared::json_forms(&values);
    parts.extend(json);
    parts
}

fn secret_values(target: &Object, secrets: &Env) -> Vec<String> {
    hidden_of(secrets.values().map(String::as_str), &forms_of(target, secrets))
}

/// The loopback address of the tunnel of a target, `host:port`.
fn tunnel_address(tunnel: &Arc<dyn Tunnel>) -> Option<String> {
    tunnel.address().map(|(host, port, _)| format!("{host}:{port}"))
}

/// What one run of mongosh is given.
struct Mongosh<'a> {
    program: &'a str,
    env: &'a Env,
    uri: Option<String>,
    database: Option<String>,
    document: String,
    read: bool,
    time_limit: Duration,
    max_bytes: usize,
    stop: Stop,
    /// As `Client::kill_at_limit`: a call and the doctor check, not the question of open.
    kill_at_limit: bool,
}

impl Mongosh<'_> {
    async fn run(self) -> Result<Output, String> {
        let mut child = Env::new();
        let values = [
            ("MGO_URI", self.uri),
            ("MGO_DB", self.database),
            ("MGO_DOC", Some(self.document)),
        ];
        for (name, value) in values {
            if let Some(value) = value {
                child.insert(name.to_owned(), value);
            }
        }
        if self.read {
            child.insert("MGO_READ".to_owned(), "1".to_owned());
        }
        // A program cannot be given such a value, and would start without the variable: Node starts nothing then. The
        // text never holds the value, which may be a secret.
        if child.values().any(|value| value.contains('\0')) {
            return Ok(Output {
                stderr: "could not start the program: a variable of the program holds a byte 0".to_owned(),
                ..Output::default()
            });
        }
        let args: Vec<String> = CLIENT_ARGS.iter().map(|arg| (*arg).to_owned()).collect();
        run_client(Client {
            program: self.program,
            fixed_args: &args,
            words: &[],
            env: self.env,
            child_env: &child,
            folder_paths: &[],
            home_in_work_folder: true,
            timeout: self.time_limit,
            max_bytes: self.max_bytes,
            stop: Some(self.stop),
            kill_at_limit: self.kill_at_limit,
            files: &[],
            input: None,
        })
        .await
        .map_err(|error| error.to_string())
    }
}

/// The connection string mongosh gets: the secret as it is without a tunnel, else through it.
fn client_uri(tunnel: Option<&str>, uri: Option<&str>) -> Result<Option<String>, String> {
    let (Some(address), Some(uri)) = (tunnel, uri) else {
        return Ok(uri.map(str::to_owned));
    };
    let through = through_tunnel(uri, address);
    through
        .map(Some)
        .ok_or_else(|| "the connection string has no scheme".to_owned())
}

fn database_of(target: &Object) -> Option<String> {
    target.get("database").map(js::to_text)
}

/// The refusal of the judged command under the rule of the decision, or none: with that rule alone when it is a rule of
/// the target, so that every way of it is tried as `decide` tried them, else with no rule (a decision after review). An
/// unmatched answer means that nothing in the command is closed.
fn run_refusal(judged: &Judged, target: &Object, rule: Option<&str>) -> Option<AllowError> {
    let rules = target.get("allow").and_then(Value::as_array);
    let listed = rule.filter(|rule| rules.is_some_and(|rules| rules.iter().any(|r| r.as_str() == Some(rule))));
    let allow = Allow::Rules(listed.map(str::to_owned).into_iter().collect());
    let check = |args: &[String], named: &[bool], tried: Option<&str>| {
        let _ = args;
        refusal_under(judged, target, named, tried)
    };
    match decide_named_with(&judged.words, &allow, check, match_mongo) {
        Decision::Refused(refused) if !refused.unmatched => Some(AllowError::new(refused.reason, refused.short)),
        _ => None,
    }
}

/// Runs one allowed call. The input is read and judged again, with the rule that allowed it, and that judged copy is
/// bounded and sent as data in the client's environment, with the fixed arguments.
async fn run_call(target: &Object, decided: &Decided, ctx: CallCtx<'_>) -> Result<Performed, String> {
    let mut document = read_command(ctx.input).map_err(|e| e.message)?;
    let judged = judge_command(&document).map_err(|e| e.message)?;
    let rule = match &decided.ruled {
        Decision::Allowed { rule, .. } => Some(rule.as_str()),
        Decision::Refused(_) => None,
    };
    if let Some(refusal) = run_refusal(&judged, target, rule) {
        return Err(refusal.message);
    }
    // A read of data goes by the read preference of the string: ksproxy decides it, never the agent.
    let writes = judged.keys.iter().any(|key| WRITING_KEYS.contains(&key.as_str()));
    let read = DATA_READS.contains(&judged.name.as_str()) && !writes;
    let millis = u64::try_from(ctx.time_limit.as_millis()).unwrap_or(u64::MAX);
    bound_command(&mut document, millis);
    let tunnel = ctx.opened.tunnel.as_ref().and_then(tunnel_address);
    if ctx.opened.tunnel.is_some() && tunnel.is_none() {
        return Err("the tunnel has no address".to_owned());
    }
    let uri = client_uri(tunnel.as_deref(), secret_uri(target, ctx.secrets))?;
    let program = target
        .get("program")
        .and_then(Value::as_str)
        .ok_or("the target names no program")?;
    let mut result = Mongosh {
        program,
        env: ctx.env,
        uri: uri.clone(),
        database: database_of(target),
        document: js::stringify(&document),
        read,
        time_limit: ctx.time_limit,
        max_bytes: ctx.max_bytes,
        stop: ctx.stop,
        kill_at_limit: true,
    }
    .run()
    .await?;
    // The core does not know the rewritten string or the loopback address, which mongosh can print in an error.
    if let Some(address) = tunnel {
        let mut hidden = secret_values(target, ctx.secrets);
        if let Some(uri) = uri {
            let json = shared::json_forms(&[&uri]);
            hidden.push(uri);
            hidden.extend(json);
        }
        hidden.push(address);
        result.stdout = hide_secrets(&result.stdout, &hidden, true);
        result.stderr = hide_secrets(&result.stderr, &hidden, true);
    }
    Ok(Performed {
        exit_code: result.exit_code,
        stdout: result.stdout,
        stderr: result.stderr,
        http_status: None,
        timed_out: result.timed_out,
        truncated: result.truncated,
        cut_off: result.cut_off,
        own_stderr: false,
    })
}

/// Whether the text of a buildInfo reply names FerretDB: a JSON document with a top-level key that starts with
/// ferretdb in any letter case.
fn is_ferret(text: &str) -> bool {
    js::parse(text).ok().and_then(|reply| {
        let keys = reply.as_object()?.keys();
        Some(keys.map(|key| js::lower(key)).any(|key| key.starts_with(FERRET_KEY)))
    }) == Some(true)
}

/// The notes of open for a read-only target: a server that is FerretDB takes a read-only user and writes all the same.
/// When the question fails there is no note.
async fn ferret_notes(target: &Object, program: &str, ctx: &OpenCtx<'_>) -> Vec<String> {
    if truthy(target, "writes") {
        return Vec::new();
    }
    let tunnel = ctx.tunnel.as_ref().and_then(tunnel_address);
    let Ok(uri) = client_uri(tunnel.as_deref(), secret_uri(target, ctx.secrets)) else {
        return Vec::new();
    };
    let output = Mongosh {
        program,
        env: ctx.env,
        uri,
        database: database_of(target),
        document: js::stringify(&json!({ "buildInfo": 1 })),
        read: false,
        time_limit: ASK,
        max_bytes: DOCTOR_MAX_BYTES,
        stop: ctx.stop.clone(),
        kill_at_limit: false,
    }
    .run()
    .await;
    match output {
        Ok(output) if output.exit_code == Some(0) && is_ferret(&output.stdout) => vec![FERRET_NOTE.to_owned()],
        _ => Vec::new(),
    }
}

/// The doctor check: the ping command through the same client and fixed script as a call, never a command of the agent.
async fn check(ctx: CheckCtx<'_>) -> Checkup {
    let answer = |ok, detail| Checkup {
        ok,
        detail,
        way_out: None,
    };
    let target = &ctx.opened.target;
    let hidden = secret_values(target, ctx.secrets);
    // The program that open resolved, or, in the trial of a tunnel, which runs before open, the one it would.
    let program = match ctx.opened.extras.get("program").and_then(Value::as_str) {
        Some(program) => program.to_owned(),
        None => match resolve_program(&paths::mongosh_bin(ctx.env), ctx.env) {
            Ok(program) => program,
            Err(error) => return answer(false, shown(&error, &hidden)),
        },
    };
    let tunnel = ctx.opened.tunnel.as_ref().and_then(tunnel_address);
    let uri = match client_uri(tunnel.as_deref(), secret_uri(target, ctx.secrets)) {
        Ok(uri) => uri,
        Err(error) => return answer(false, error),
    };
    let stop = ctx.stop.clone();
    let output = Mongosh {
        program: &program,
        env: ctx.env,
        uri,
        database: database_of(target),
        document: js::stringify(&json!({ "ping": 1 })),
        read: false,
        time_limit: ctx.time_limit,
        max_bytes: DOCTOR_MAX_BYTES,
        stop: ctx.stop,
        kill_at_limit: true,
    }
    .run()
    .await;
    let output = match output {
        Ok(output) => output,
        Err(error) => return answer(false, shown(&error, &hidden)),
    };
    let result = ksp_base::doctor::Checked {
        exit_code: output.exit_code,
        stdout: &output.stdout,
        stderr: &output.stderr,
        timed_out: output.timed_out,
        reason: None,
    };
    let describe = |text: &str| {
        let reply = js::parse(text).ok()?;
        let ok = reply.get("ok").and_then(Value::as_f64) == Some(1.0);
        ok.then(|| "ping answered".to_owned())
    };
    let verdict = client_verdict(&result, "mongosh", &describe, &hidden, *stop.borrow());
    answer(verdict.ok, verdict.detail)
}

/// The simplest document of the words of a rule's sample: {} for no words, which the reader refuses.
fn sample_document(words: &[String]) -> Value {
    let Some((name, rest)) = words.split_first() else {
        return json!({});
    };
    if name == "explain" && !rest.is_empty() {
        return json!({ "explain": sample_document(rest) });
    }
    let value = rest.first().map_or_else(|| 1.into(), |word| Value::from(word.as_str()));
    let mut document = Object::new();
    document.insert(name.clone(), value);
    if name == "aggregate" {
        document.insert("pipeline".into(), json!([]));
    }
    document.into()
}

fn rules_of(target: &Object, key: &str) -> Vec<String> {
    let list = target.get(key).and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The index N of a warning that starts with allow[N] or block[N].
fn index_of(warning: &str) -> usize {
    let inside = warning.split_once('[').map_or("", |(_, rest)| rest);
    let number = inside.split_once(']').map_or("", |(number, _)| number);
    number.parse().unwrap_or(0)
}

/// The value of a field as a template string writes it.
fn template(target: &Object, key: &str) -> String {
    target.get(key).map_or_else(|| "undefined".to_owned(), js::to_text)
}

fn code(items: &[&str]) -> String {
    let coded: Vec<String> = items.iter().map(|item| format!("`{item}`")).collect();
    coded.join(", ")
}

/// A list written with commas, its last two joined by and.
fn and(text: &str) -> String {
    match text.rsplit_once(", ") {
        Some((before, last)) => format!("{before} and {last}"),
        None => text.to_owned(),
    }
}

fn agent_lines(target: &Object) -> Vec<String> {
    let name = template(target, "name");
    let database = template(target, "database");
    let allow = Allow::Rules(rules_of(target, "allow"));
    let writes = truthy(target, "writes");
    let commands = WRITE_COMMANDS.join(", ");
    let mut lines = vec![
        format!(
            "- Tool: `mongodb_command` with `target: \"{name}\"` and `command`: one JSON document in MongoDB's command format, the command name as its first key, for example `{{\"find\": \"orders\", \"filter\": {{\"status\": \"open\"}}, \"limit\": 10}}`. It runs against the database `{database}`. Values such as ObjectId and dates are written in Extended JSON: `{{\"$oid\": \"...\"}}`, `{{\"$date\": \"...\"}}`."
        ),
        format!("- Allowed commands: {}", describe_allow(&allow)),
    ];
    let block = rules_of(target, "block");
    if !block.is_empty() {
        let blocked = describe_block(&block);
        lines.push(format!(
            "- Blocked commands: {blocked} (refused whatever is allowed, and never sent to a reviewer)"
        ));
    }
    lines.push("- A rule sees the command name and, when its value is a string, the collection: `find orders`, `aggregate orders`, `listCollections`. For `explain` it sees `explain` and the words of the command inside it.".to_owned());
    lines.push(if writes {
        format!("- Writes: the commands that change data ({commands}) run when a rule allows them, and are never sent to the reviewer. Every other command outside the read list (eval, mapReduce, getMore, killCursors, applyOps, bulkWrite, renameCollection, deleteIndexes, the user, role, replica set and server administration commands) runs only when a rule names its command word.")
    } else {
        format!("- Writes are off: only the read and diagnostic commands (find, aggregate, count, distinct, the list and stats commands, ping, hello, explain) run on this target, when a rule allows them. The commands that change data ({commands}) and every other command do not run on this target, also when a rule names them.")
    });
    let out = if writes {
        "`$out` and `$merge` write to the collection that they name, also in another database."
    } else {
        "`$out` and `$merge` write to a collection and do not run on this target."
    };
    lines.push(format!(
        "- Refused unless the rule that allows the command names them with an ending, such as `find orders +key:$where`: the keys {} and the stages {} anywhere in the document. {out}",
        and(&code(&FORBIDDEN_KEYS)),
        and(&code(&FORBIDDEN_STAGES))
    ));
    lines.push(format!(
        "- The client sets the database, the session and the transaction: a top-level key that starts with `$`, and {}, are refused.",
        and(&code(&PROTOCOL_KEYS))
    ));
    lines.push(format!("- Results are bounded: `find` returns at most {RESULT_LIMIT} documents in one batch (a smaller `limit` is kept), `aggregate` returns its first batch of at most {RESULT_LIMIT}, `getMore` returns a batch of at most {RESULT_LIMIT}. An open cursor is closed, or, when the close fails or another server of the set answers it, left to end on the server by itself; a line on stderr says more results exist; narrow the filter or use `skip` to see more. find, aggregate, count, distinct, listCollections, collStats and dbStats stop on the server just before the call's time limit, and so does the command inside explain."));
    lines.push(if truthy(target, "joins") {
        "- `$lookup`, `$graphLookup` and `$unionWith` read other collections than the one the rules see; a command that uses them is never sent to the reviewer.".to_owned()
    } else {
        "- `$lookup`, `$graphLookup` and `$unionWith` are refused on this target, because they read collections other than the one the rules see. So is `create` with `viewOn` or `pipeline`, which makes a view over another collection.".to_owned()
    });
    lines
}

/// The mongodb kind.
#[derive(Debug, Clone, Copy, Default)]
pub struct MongodbKind;

impl Kind for MongodbKind {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn definition(&self) -> Value {
        json!({
            "name": "mongodb_command",
            "description": "Run one command on a mongodb target the user opened. The user fixed the server, the credential and the database; give one JSON document in MongoDB's command format, the command name first, for example {\"find\": \"orders\", \"filter\": {\"status\": \"open\"}}. Each command is checked against the target's allowlist and logged; results are bounded.",
            "inputSchema": {
                "type": "object",
                "required": ["target", "command"],
                "additionalProperties": false,
                "properties": {
                    "target": { "type": "string", "description": "Target name from list_targets" },
                    "command": { "type": "object", "description": "One command document, the command name as its first key, for example {\"count\": \"orders\", \"query\": {\"status\": \"open\"}}" },
                    "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 600, "default": 60 },
                },
            },
        })
    }

    fn tool_bullet(&self) -> &'static str {
        "- `mongodb_command { target, command, timeout_seconds? }` - run one allowlisted command document on a mongodb target."
    }

    /// The call as the audit entry records it: the command name and the collection, never any other value.
    fn audited_detail(&self, call: &Value) -> Option<Value> {
        let first = call
            .get("command")
            .and_then(Value::as_object)
            .and_then(|d| d.iter().next());
        let name = first.map(|(name, _)| clip(name, 64));
        let collection = first
            .and_then(|(_, value)| value.as_str())
            .map(|value| clip(value, 128));
        Some(json!({ "command": name, "collection": collection }))
    }

    fn detail_text(&self, recorded: &Object) -> Option<String> {
        let Some(command) = recorded.get("command").and_then(Value::as_str) else {
            return Some("(invalid)".to_owned());
        };
        Some(match recorded.get("collection").and_then(Value::as_str) {
            Some(collection) => format!("{command} {collection}"),
            None => command.to_owned(),
        })
    }

    fn sample(&self) -> Vec<Object> {
        let sample = json!({
            "name": "orders-db",
            "uriEnv": "ORDERS_MONGO_URI",
            "database": "shop",
            "description": "orders, read only",
            "joins": false,
            "allow": ["find orders", "count *", "aggregate orders", "listCollections"],
        });
        sample.as_object().cloned().into_iter().collect()
    }

    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        checks::check_keys(entry, &MONGODB_KEYS, place)?;
        let uri_env = entry.get("uriEnv").unwrap_or(&Value::Null);
        let uri_env = checks::check_secret_variable(uri_env, &format!("{place}: uriEnv"), "the connection string")?;
        let database = check_database(entry.get("database"), place)?;
        let writes = check_flag(entry.get("writes"), place, "writes")?;
        let joins = check_flag(entry.get("joins"), place, "joins")?;
        let allow = check_mongo_allow(entry, place)?;
        let block = check_mongo_block(entry, place)?;
        let description = entry.get("description").filter(|d| !d.is_null()).cloned();
        let mut target = Object::new();
        let mut put = |key: &str, value: Value| target.insert(key.to_owned(), value);
        put("kind", "mongodb".into());
        put("name", entry.get("name").cloned().unwrap_or(Value::Null));
        put("uriEnv", uri_env.into());
        put("database", database.into());
        put("writes", writes.into());
        put("joins", joins.into());
        put("description", description.unwrap_or_else(|| "".into()));
        put("allow", allow.clone().into());
        put("block", block.into());
        let allow = Allow::Rules(allow);
        target.extend(checks::check_review(entry, place, ctx.reviewers, &allow, false)?);
        Ok(target)
    }

    fn secrets(&self, target: &Object) -> Secrets {
        Secrets {
            env: target
                .get("uriEnv")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .into_iter()
                .collect(),
            ..Secrets::default()
        }
    }

    fn opening_message(&self, target: &Object, _: Option<&str>) -> String {
        let writes = if truthy(target, "writes") {
            "writes allowed by rule"
        } else {
            "read only"
        };
        format!(
            "database {}, connection string from {}, {writes}",
            template(target, "database"),
            uri_env(target)
        )
    }

    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        let resolved = uri_problem(target, ctx.secrets)
            .map_or_else(|| resolve_program(&paths::mongosh_bin(ctx.env), ctx.env), Err);
        Box::pin(async move {
            let program = resolved.map_err(OpenFailed::from)?;
            let notes = ferret_notes(target, &program, &ctx).await;
            // A stop asked while the question ran: the target is not opened, as start stops.
            if *ctx.stop.borrow() {
                return Err(OpenFailed::from("stopped".to_owned()));
            }
            let mut extras = Object::new();
            extras.insert("program".into(), program.into());
            Ok(Opened {
                target: target.clone(),
                extras,
                notes,
                ..Opened::default()
            })
        })
    }

    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        let target = &opened.target;
        let mut record = Object::new();
        record.insert("kind".into(), "mongodb".into());
        let copy = |record: &mut Object, keys: &[&str]| {
            for key in keys {
                if let Some(value) = target.get(*key) {
                    record.insert((*key).to_owned(), value.clone());
                }
            }
        };
        copy(&mut record, &["name", "description", "allow"]);
        let blocks = match target.get("block") {
            Some(Value::Array(rules)) => !rules.is_empty(),
            Some(Value::String(text)) => !text.is_empty(),
            _ => false,
        };
        if blocks {
            copy(&mut record, &["block"]);
        }
        copy(&mut record, &["database", "uriEnv", "writes", "joins"]);
        if let Some(program) = opened.extras.get("program") {
            record.insert("program".into(), program.clone());
        }
        record.insert("state".into(), "up".into());
        if ctx.reviewed {
            record.insert("review".into(), true.into());
        }
        record
    }

    fn down_message(&self, _: &Object, _: &str, _: &Opened) -> String {
        "the call service is not answering".to_owned()
    }

    fn back_message(&self) -> &'static str {
        "the call service is back"
    }

    /// The reader and the checks of the shape, then the rules: a rule that matches allows the command when nothing is
    /// left closed. A refusal of the reader or of a closed thing has no unmatched, so no reviewer sees it.
    fn decide(&self, target: &Object, input: &Value, _: &Env) -> Decided {
        let judged = read_command(input).and_then(|document| judge_command(&document));
        let judged = match judged {
            Ok(judged) => judged,
            Err(error) => {
                let trace = trace_when_marking(|| reader_trace(&error));
                let mut decided = Decided::from(error);
                if let Decision::Refused(refused) = &mut decided.ruled {
                    refused.trace = trace;
                }
                return decided;
            }
        };
        let thrown = |message: String| Decided::from(AllowError::new(message.clone(), message));
        let block = match read_block(target.get("block")) {
            Ok(block) => block,
            Err(error) => return thrown(error),
        };
        if let Some(blocked) = block_refusal(&judged.words, &block) {
            return blocked.into();
        }
        let allow = match Allow::read(target.get("allow").unwrap_or(&Value::Null)) {
            Ok(allow) => allow,
            Err(error) => return thrown(error),
        };
        let check = |_: &[String], named: &[bool], rule: Option<&str>| refusal_under(&judged, target, named, rule);
        let ruled = decide_named_with(&judged.words, &allow, check, match_mongo);
        // The reviewer sees only the words.
        let why = if judged.write {
            Some(WRITE_NOT_REVIEWED)
        } else {
            judged.join.is_some().then_some(JOIN_NOT_REVIEWED)
        };
        let unmatched = matches!(&ruled, Decision::Refused(refused) if refused.unmatched);
        let mut decided = Decided::from(ruled);
        decided.argv = Some(judged.words.clone());
        decided.not_reviewed = why.filter(|_| unmatched).map(str::to_owned);
        decided
    }

    /// ksproxy check mongo NAME DOCUMENT: the words joined into one JSON document; text that is not JSON is passed on
    /// as a string, which the reader refuses.
    fn check_input(&self, words: &[String]) -> Value {
        let text = words.join(" ");
        let command = js::parse(&text).unwrap_or(Value::String(text));
        json!({ "command": command })
    }

    fn brokered(&self) -> bool {
        true
    }

    fn perform<'a>(
        &'a self,
        target: &'a Object,
        decided: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        Box::pin(run_call(target, decided, ctx))
    }

    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        Box::pin(check(ctx))
    }

    fn hidden_forms(&self, target: &Object, secrets: &Env) -> Vec<String> {
        forms_of(target, secrets)
    }

    /// Through a tunnel mongosh gets a loopback port of start, and the connection string with its host list replaced.
    fn tunnel_way(&self) -> TunnelWay {
        TunnelWay::Listener
    }

    fn value_problem(&self, target: &Object, secrets: &Env, _tunnelled: bool) -> Option<String> {
        uri_problem(target, secrets)
    }

    fn tunnel_to(&self, target: &Object, secrets: &Env) -> Result<String, String> {
        if let Some(problem) = uri_problem(target, secrets) {
            return Err(problem);
        }
        service_address(secret_uri(target, secrets).unwrap_or_default()).map_err(str::to_owned)
    }

    /// The slow regex rules, each word rule that a field stops, each ending of WRITING_KEYS on a target without writes,
    /// and each rule that a block rule makes dead, in the order of the rules. The slow block rules come first.
    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        let rules = rules_of(target, "allow");
        let allow = Allow::Rules(rules.clone());
        let block = rules_of(target, "block");
        let stripped = Allow::Rules(rules.iter().map(|rule| rule_endings(rule).0).collect());
        // A field is judged without the block list, under the one rule, with its endings.
        let sample = |words: &[String], _: &str, i: usize| {
            let mut one = target.clone();
            one.insert("block".into(), json!([]));
            one.insert("allow".into(), json!([rules.get(i)]));
            let call = json!({ "command": sample_document(words) });
            self.decide(&one, &call, &Env::new()).ruled
        };
        let tokens = |rule: &str| {
            (!is_regex_rule(rule)).then(|| {
                let words = rule_endings(rule).0;
                split_words(&words)
                    .into_iter()
                    .filter(|w| !w.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
        };
        let (mut first, others): (Vec<String>, Vec<String>) = block_warnings_with(&allow, &block, tokens)
            .into_iter()
            .partition(|w| w.starts_with("block["));
        first.extend(block.iter().enumerate().filter_map(|(i, rule)| key_warning(i, rule)));
        first.sort_by_key(|w| index_of(w));
        let mut rest = allow_warnings(&allow);
        rest.extend(field_warnings(&stripped, sample));
        if !truthy(target, "writes") {
            for (i, rule) in rules.iter().enumerate() {
                let writing = |name: &String| WRITING_KEYS.contains(&name.as_str());
                rest.extend(
                    rule_endings(rule).1.into_iter().filter(writing).map(|name| {
                        format!("allow[{i}]: the ending +key:{name} never opens anything: {WRITES_NEEDED}")
                    }),
                );
            }
        }
        rest.extend(others);
        rest.sort_by_key(|w| index_of(w));
        first.extend(rest);
        Some(first)
    }

    fn cut_hint(&self) -> Option<&'static str> {
        Some("a filter, a projection and a limit; page with _id greater than the last one")
    }

    fn agent_section(&self, target: &Object) -> String {
        let description = if truthy(target, "description") {
            format!(" - {}", template(target, "description"))
        } else {
            String::new()
        };
        let mut lines = vec![
            format!("### mongodb target `{}`{description}", template(target, "name")),
            String::new(),
        ];
        lines.extend(agent_lines(target));
        if target.get("review") == Some(&Value::Bool(true)) {
            lines.push(shared::REVIEWED.to_owned());
        }
        lines.join("\n")
    }
}
