//! The redis kind (src/kinds/redis/index.js): ksproxy start speaks the Redis protocol itself through the resp engine and
//! holds the password. A target with `uriEnv` takes its connection from a string in a variable (connection.rs).

use super::connection::{self, redis_connection, secret_forms, string_forms, uri_env};
use super::words;
use ksp_base::allowlist::{
    Allow, AllowError, Decision, Refusal, allow_warnings, decide_named_with, describe_allow, field_warnings,
    is_regex_rule, match_named, match_rule, reader_trace, trace_when_marking,
};
use ksp_base::block::{block_refusal_with, block_warnings_with, describe_block, read_block};
use ksp_base::checks::{self, Checked, InventoryError};
use ksp_base::doctor::{DOCTOR_MAX_BYTES, hidden_of, resp_verdict};
use ksp_base::resp::{Connect, Exchange, escape_text, exchange};
use ksp_base::string_target::{NO_CONNECTION, STAND_IN_HOST, check_uri_env, with_target};
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Checkup, Decided, Detail, Kind, Names, OpenCtx, OpenFailed, Opened, Performed, RecordCtx,
    Secrets, Tool, Tunnel, TunnelWay, ValidateCtx,
};
use ksp_base::{Env, Object, js, shared};
use serde_json::{Value, json};
use std::io;
use std::net::Ipv6Addr;
use std::sync::Arc;

const REDIS_KEYS: [&str; 11] = [
    "name",
    "host",
    "port",
    "tls",
    "db",
    "userEnv",
    "passwordEnv",
    "description",
    "allow",
    "block",
    "review",
];
/// The warning of a regex block rule whose plain start writes the command name or the subcommand in small letters.
const CASE_WARNING: &str = "this pattern writes the command name or the subcommand in small letters, but a regex rule sees them in capitals, so it never matches";

static NAMES: Names = Names {
    key: "redis",
    flag: Some("redis"),
    label: "rds",
    word: "redis",
    noun: "redis target",
    count_noun: "redis target(s)",
};

static TOOL: Tool = Tool {
    name: "redis_command",
    name_key: "target",
    detail_key: "command",
    detail: Detail::Text,
};

/// `net.isIP(value) === 6`: an address with an optional zone; an IPv4 address is a host name by its form too.
fn is_ipv6(value: &str) -> bool {
    let (address, zone) = match value.split_once('%') {
        Some((address, zone)) => (address, Some(zone)),
        None => (value, None),
    };
    let zone_ok =
        zone.is_none_or(|z| !z.is_empty() && z.chars().all(|c| c.is_ascii_alphanumeric() || "-.:".contains(c)));
    zone_ok && address.parse::<Ipv6Addr>().is_ok()
}

fn is_host_name(value: &str) -> bool {
    value.len() <= 253
        && value.starts_with(|c: char| c.is_ascii_alphanumeric())
        && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// `checkHostName`: a host name or an IP address.
pub fn check_host_name(value: Option<&Value>, place: &str) -> Checked<String> {
    match value
        .and_then(Value::as_str)
        .filter(|host| is_host_name(host) || is_ipv6(host))
    {
        Some(host) => Ok(host.to_owned()),
        None => Err(InventoryError(format!(
            "{place}: host: must be a host name or an IP address"
        ))),
    }
}

fn host_of_a_string(host: &str) -> Result<(), String> {
    check_host_name(Some(&host.into()), "").map(drop).map_err(|e| e.0)
}

fn check_tls(value: Option<&Value>, place: &str) -> Checked<bool> {
    match value {
        None => Ok(false),
        Some(value) => value
            .as_bool()
            .ok_or_else(|| InventoryError(format!("{place}: tls: must be true or false"))),
    }
}

/// The two variable names, each null when absent; a user name needs a password.
fn check_credentials(entry: &Object, place: &str) -> Checked<(Value, Value)> {
    let password_env = match entry.get("passwordEnv") {
        None => Value::Null,
        Some(value) => checks::check_secret_variable(value, &format!("{place}: passwordEnv"), "the password")?.into(),
    };
    let Some(user) = entry.get("userEnv") else {
        return Ok((Value::Null, password_env));
    };
    let user = checks::check_secret_variable(user, &format!("{place}: userEnv"), "the user name")?;
    if password_env.is_null() {
        return Err(InventoryError(format!("{place}: userEnv: needs passwordEnv as well")));
    }
    Ok((user.into(), password_env))
}

fn validate_written(entry: &Object, place: &str, reviewers: &Object) -> Checked<Object> {
    checks::check_keys(entry, &REDIS_KEYS, place)?;
    let host = check_host_name(entry.get("host"), place)?;
    let port = checks::check_integer(entry.get("port"), 6379.into(), 1, 65535, &format!("{place}: port"))?;
    let tls = check_tls(entry.get("tls"), place)?;
    let db = checks::check_integer(entry.get("db"), 0.into(), 0, 65535, &format!("{place}: db"))?;
    let (user_env, password_env) = check_credentials(entry, place)?;
    let allow = checks::check_allow(entry, place, true, false)?;
    let block = checks::check_block(entry, place)?;
    let description = entry.get("description").filter(|d| !d.is_null()).cloned();
    let mut target = Object::new();
    let mut put = |key: &str, value: Value| target.insert(key.to_owned(), value);
    put("kind", "redis".into());
    put("name", entry.get("name").cloned().unwrap_or(Value::Null));
    put("host", host.into());
    put("port", port);
    put("tls", tls.into());
    put("db", db);
    put("userEnv", user_env);
    put("passwordEnv", password_env);
    put("description", description.unwrap_or_else(|| "".into()));
    put(
        "allow",
        match &allow {
            Allow::Any => "any".into(),
            Allow::Rules(rules) => rules.clone().into(),
        },
    );
    put("block", block.into());
    target.extend(checks::check_review(entry, place, reviewers, &allow, false)?);
    Ok(target)
}

/// The value of a field as a template string writes it.
fn shown(target: &Object, key: &str) -> String {
    target.get(key).map_or_else(|| "undefined".to_owned(), js::to_text)
}

fn truthy(target: &Object, key: &str) -> bool {
    target.get(key).is_some_and(js::is_truthy)
}

fn is_null(target: &Object, key: &str) -> bool {
    target.get(key) == Some(&Value::Null)
}

/// A list of rules that a session file may hold in another form: then none.
fn allow_of(target: &Object) -> Allow {
    let value = target.get("allow").unwrap_or(&Value::Null);
    Allow::read(value).unwrap_or(Allow::Rules(Vec::new()))
}

fn auth_text(target: &Object) -> String {
    if is_null(target, "passwordEnv") {
        return "no password".to_owned();
    }
    let password = shown(target, "passwordEnv");
    if is_null(target, "userEnv") {
        return format!("password from {password}");
    }
    format!("user from {} and password from {password}", shown(target, "userEnv"))
}

/// The login that an entry with `uriEnv` names itself, after a comma, or nothing: the login of the string is not named.
fn login_text(target: &Object) -> String {
    if is_null(target, "passwordEnv") {
        return String::new();
    }
    let password = shown(target, "passwordEnv");
    if is_null(target, "userEnv") {
        return format!(", password from {password}");
    }
    format!(", user from {} and password from {password}", shown(target, "userEnv"))
}

/// The plain matcher of a block rule: the rule with its command name and subcommand in capitals, as the words of the
/// command are. A regex rule is never given to it.
fn match_block(args: &[String], rule: &str) -> bool {
    match_rule(args, &words::rule_words(rule).join(" "))
}

fn block_refusal(words: &[String], block: &[String]) -> Option<Decision> {
    block_refusal_with(words, block, match_block, |args, rule| match_named(args, rule, 0))
}

/// The tokens of a word rule for the cover test, in capitals as the matcher sees them; none for a regex rule.
fn word_tokens(rule: &str) -> Option<Vec<String>> {
    (!is_regex_rule(rule)).then(|| words::rule_words(rule))
}

/// The warnings of one block rule that are the kind's own.
fn own_block_warnings(i: usize, rule: &str) -> Vec<String> {
    let mut lines = Vec::new();
    if words::regex_rule_case(rule) {
        lines.push(CASE_WARNING.to_owned());
    } else if let Some(word) = words::regex_rule_word(rule) {
        let upper = js::ascii_upper(&word);
        lines.push(format!(
            "this pattern writes \"{word}\", a command name, in small letters: a regex rule sees the command name in capitals ({upper}), so this matches {word} only as another word, such as a key"
        ));
    }
    let star =
        word_tokens(rule).and_then(|tokens| tokens.into_iter().find(|t| t.contains('*') && t != "*" && t != "\\*"));
    if let Some(star) = star {
        let ending = match star.strip_suffix('*') {
            Some(start) => format!("write a regex(...) rule for every word that starts with {start}"),
            None => "write a regex(...) rule for a pattern".to_owned(),
        };
        lines.push(format!(
            "the star in \"{star}\" is a plain character here, so this rule matches only the word {star}; {ending}"
        ));
    }
    lines.into_iter().map(|line| format!("block[{i}]: {line}")).collect()
}

/// The index in `list[index]: ...`.
fn index_of(warning: &str) -> usize {
    let inside = warning.split_once('[').map_or("", |(_, rest)| rest);
    let number = inside.split_once(']').map_or("", |(number, _)| number);
    number.parse().unwrap_or(0)
}

fn refusal_of(refused: Refusal) -> AllowError {
    AllowError::new(refused.reason, refused.short)
}

/// The refusal of the command at the call, or none. A call that a rule of the list allowed is judged again with only that
/// rule, so that every way of matching that the decision tried is tried again. A call that the reviewer approved (its
/// decision holds the command) or that "any" allowed names nothing: only a closed command is refused.
fn recheck(target: &Object, decided: &Decided, given: &[String], normal: &[String]) -> Option<AllowError> {
    let check = |args: &[String], named: &[bool], _: Option<&str>| words::command_refusal(given, args, named);
    let rule = match &decided.ruled {
        Decision::Allowed { rule, .. } if decided.command.is_none() => Some(rule),
        _ => None,
    };
    let listed = |rule: &&String| {
        let rules = target.get("allow").and_then(Value::as_array);
        rules.is_some_and(|rules| rules.iter().any(|r| r.as_str() == Some(rule)))
    };
    let Some(rule) = rule.filter(listed) else {
        return check(normal, &[], None).map(refusal_of);
    };
    let allow = Allow::Rules(vec![rule.clone()]);
    match decide_named_with(normal, &allow, check, words::match_command_named) {
        Decision::Allowed { .. } => None,
        Decision::Refused(refused) => Some(AllowError::new(refused.reason, refused.short)),
    }
}

/// What a connection of this target needs: its own settings, the credentials, and, behind a tunnel, the way to take the
/// tunnel's stream as the socket.
struct Link<'a> {
    host: &'a str,
    port: u16,
    tls: bool,
    db: u32,
    user: Option<&'a str>,
    password: Option<&'a str>,
}

impl<'a> Link<'a> {
    /// An error for a target that names no server: nothing is sent then.
    fn of(target: &'a Object, secrets: &'a Env) -> Result<Self, String> {
        let number = |key: &str| target.get(key).and_then(Value::as_u64);
        let secret = |key: &str| {
            let name = target.get(key).filter(|v| !v.is_null()).map(js::to_text)?;
            secrets.get(&name).map(String::as_str)
        };
        let wrong = || "the target names no server".to_owned();
        Ok(Link {
            host: target.get("host").and_then(Value::as_str).ok_or_else(wrong)?,
            port: number("port").and_then(|p| u16::try_from(p).ok()).ok_or_else(wrong)?,
            tls: truthy(target, "tls"),
            db: match target.get("db") {
                None => 0,
                Some(_) => number("db").and_then(|db| u32::try_from(db).ok()).ok_or_else(wrong)?,
            },
            user: secret("userEnv"),
            password: secret("passwordEnv"),
        })
    }

    async fn exchange(
        self,
        words: &[String],
        tunnel: Option<Arc<dyn Tunnel>>,
        time_limit: std::time::Duration,
        max_bytes: usize,
        stop: ksp_base::traits::Stop,
    ) -> ksp_base::resp::Answer {
        let connect = tunnel.map(|tunnel| -> Connect<'_> {
            Box::new(move || Box::pin(async move { tunnel.connect().await.map_err(io::Error::other) }))
        });
        exchange(Exchange {
            host: self.host,
            port: self.port,
            tls: self.tls,
            user: self.user,
            password: self.password,
            db: self.db,
            words,
            timeout: time_limit,
            max_bytes,
            stop,
            connect,
        })
        .await
    }
}

/// The values of the secrets as a reply shows them inside a string.
fn escaped(secrets: &Env) -> Vec<String> {
    secrets.values().map(|value| escape_text(value)).collect()
}

async fn run(target: &Object, decided: &Decided, ctx: CallCtx<'_>) -> Result<Performed, String> {
    let inner = connection::inner(target, ctx.secrets, &host_of_a_string).map_err(|_| NO_CONNECTION.to_owned())?;
    // The command is read and checked again with the rule that allowed it, so that no path (a reviewer's approval
    // included, which names nothing) can send what `decide` would refuse.
    let given = words::read_command(ctx.input).map_err(|e| e.message)?;
    let normal = words::normalize_words(&given);
    let block = read_block(inner.target.get("block"))?;
    if let Some(Decision::Refused(refused)) = block_refusal(&normal, &block) {
        return Err(refused.reason);
    }
    if let Some(refused) = recheck(&inner.target, decided, &given, &normal) {
        return Err(refused.message);
    }
    let link = Link::of(&inner.target, &inner.secrets)?;
    let tunnel = ctx.opened.tunnel.clone();
    let answer = link
        .exchange(&normal, tunnel, ctx.time_limit, ctx.max_bytes, ctx.stop)
        .await;
    Ok(Performed {
        exit_code: answer.exit_code,
        stdout: answer.stdout,
        stderr: answer.stderr,
        http_status: None,
        timed_out: answer.timed_out,
        truncated: answer.truncated,
        cut_off: false,
        own_stderr: answer.own_stderr,
    })
}

async fn check(ctx: CheckCtx<'_>) -> Checkup {
    let answer = |ok, detail: String| Checkup {
        ok,
        detail,
        way_out: None,
    };
    let inner = match connection::inner(&ctx.opened.target, ctx.secrets, &host_of_a_string) {
        Ok(inner) => inner,
        Err(error) => return answer(false, error),
    };
    let opened = with_target(ctx.opened, &inner.target);
    let hidden = hidden_of(inner.secrets.values().map(String::as_str), &escaped(&inner.secrets));
    let link = match Link::of(&inner.target, &inner.secrets) {
        Ok(link) => link,
        Err(error) => return answer(false, error),
    };
    let tunnel = opened.tunnel.clone();
    let stop = ctx.stop.clone();
    // PING through the same exchange as a call, never a command of the agent.
    let ping = ["PING".to_owned()];
    let result = link
        .exchange(&ping, tunnel, ctx.time_limit, DOCTOR_MAX_BYTES, ctx.stop)
        .await;
    let checked = ksp_base::doctor::Checked {
        exit_code: result.exit_code,
        stdout: &result.stdout,
        stderr: &result.stderr,
        timed_out: result.timed_out,
        reason: None,
    };
    let verdict = resp_verdict(&checked, &hidden, *stop.borrow());
    answer(verdict.ok, verdict.detail)
}

/// The redis kind.
#[derive(Debug, Clone, Copy, Default)]
pub struct RedisKind;

impl Kind for RedisKind {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn definition(&self) -> Value {
        json!({
            "name": "redis_command",
            "description": "Run one Redis command on a redis target the user opened. The user fixed the server and the credential; give the command as plain words, for example \"GET user:42\". Each command is checked against the target's allowlist and logged.",
            "inputSchema": {
                "type": "object",
                "required": ["target", "command"],
                "additionalProperties": false,
                "properties": {
                    "target": { "type": "string", "description": "Target name from list_targets" },
                    "command": { "type": "string", "description": "One Redis command as plain words separated by spaces, at most 4096 bytes and 64 words; a quote or a backslash only in a word that a rule names" },
                    "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 600, "default": 60 },
                },
            },
        })
    }

    fn tool_bullet(&self) -> &'static str {
        "- `redis_command { target, command, timeout_seconds? }` - run one Redis command on a redis target."
    }

    fn sample(&self) -> Vec<Object> {
        let sample = json!({
            "name": "cache",
            "host": "cache.internal",
            "port": 6379,
            "passwordEnv": "REDIS_PASSWORD",
            "description": "cache, read only",
            "allow": ["GET *", "TTL *", "HGETALL *", "KEYS user:*", "INFO ..."],
        });
        sample.as_object().cloned().into_iter().collect()
    }

    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        if !entry.contains_key("uriEnv") {
            return validate_written(entry, place, ctx.reviewers);
        }
        // The rules of the entry, with userEnv as the only login: redis has no written user.
        let uri = check_uri_env(entry, place, &["userEnv"])?;
        let mut rest = entry.clone();
        rest.shift_remove("uriEnv");
        rest.insert("host".into(), STAND_IN_HOST.into());
        let mut target = validate_written(&rest, place, ctx.reviewers)?;
        target.insert("host".into(), Value::Null);
        target.insert("port".into(), Value::Null);
        if !rest.contains_key("db") {
            target.insert("db".into(), Value::Null);
        }
        if let Some(uri) = uri {
            target.insert("uriEnv".into(), uri.uri_env.into());
            target.insert("tlsNamed".into(), uri.tls_named.into());
        }
        Ok(target)
    }

    fn secrets(&self, target: &Object) -> Secrets {
        let text = |key: &str| target.get(key).and_then(Value::as_str).map(str::to_owned);
        let user = text("userEnv");
        let env = uri_env(target)
            .into_iter()
            .chain(user.clone())
            .chain(text("passwordEnv"))
            .collect();
        Secrets {
            env,
            users: user.into_iter().collect(),
            ..Secrets::default()
        }
    }

    fn opening_message(&self, target: &Object, _: Option<&str>) -> String {
        let tls = if truthy(target, "tls") { " over TLS" } else { "" };
        let zero = target.get("db").and_then(Value::as_f64) == Some(0.0);
        let database = format!(", database {}", shown(target, "db"));
        if let Some(name) = uri_env(target) {
            let db = if zero || is_null(target, "db") { "" } else { &database };
            return format!("connection string from {name}{tls}{db}{}", login_text(target));
        }
        let db = if zero { "" } else { &database };
        format!(
            "{}:{}{tls}{db}, {}",
            shown(target, "host"),
            shown(target, "port"),
            auth_text(target)
        )
    }

    fn tunnel_way(&self) -> TunnelWay {
        TunnelWay::Streams
    }

    /// The service address for the tunnel: the target's own host and port, an IPv6 host in brackets. The server of a
    /// string comes from the secrets; a string that does not make a connection gives its text, so that the target is
    /// skipped before any tunnel is made.
    fn tunnel_to(&self, target: &Object, secrets: &Env) -> Result<String, String> {
        let made = redis_connection(target, secrets, &host_of_a_string)?;
        let host = match made.target.get("host") {
            Some(Value::String(host)) => host.clone(),
            Some(Value::Null) => return Err("Cannot read properties of null (reading 'includes')".to_owned()),
            None => return Err("Cannot read properties of undefined (reading 'includes')".to_owned()),
            Some(_) => return Err("target.host.includes is not a function".to_owned()),
        };
        let port = shown(&made.target, "port");
        Ok(if host.contains(':') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        })
    }

    fn tunnel_checks_certificate(&self, target: &Object) -> bool {
        target.get("tls") == Some(&Value::Bool(true))
    }

    /// What open would refuse in these values, before it connects anywhere: it names the source and never a value.
    fn value_problem(&self, target: &Object, secrets: &Env, _tunnelled: bool) -> Option<String> {
        redis_connection(target, secrets, &host_of_a_string).err()
    }

    /// The user name and the password as a reply shows them inside a string, escaped; the core hides them with the
    /// values. For a string, also every text that is hidden for it.
    fn hidden_forms(&self, target: &Object, secrets: &Env) -> Vec<String> {
        let mut forms = escaped(secrets);
        if uri_env(target).is_some() {
            forms.extend(string_forms(target, secrets));
        }
        forms
    }

    /// The forms that are only the user of the string, which start does not count in its warning on short secrets. A
    /// form that is also a form of a secret is left out of this list, so it is counted.
    fn user_forms(&self, target: &Object, secrets: &Env) -> Vec<String> {
        if uri_env(target).is_none() {
            return Vec::new();
        }
        let mut secret = escaped(secrets);
        secret.extend(secret_forms(target, secrets));
        let mut forms = connection::user_forms(target, secrets);
        forms.retain(|form| !secret.contains(form));
        forms
    }

    /// The connection is made first, so that a target whose secrets do not make one is skipped and never remembered.
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        let made = redis_connection(target, ctx.secrets, &host_of_a_string);
        Box::pin(async move {
            let notes = made.map_err(OpenFailed::from)?.notes;
            Ok(Opened {
                target: target.clone(),
                notes,
                ..Opened::default()
            })
        })
    }

    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        let target = &opened.target;
        let mut record = Object::new();
        record.insert("kind".into(), "redis".into());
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
        copy(&mut record, &["host", "port", "tls", "db", "userEnv", "passwordEnv"]);
        record.insert("state".into(), "up".into());
        if ctx.reviewed {
            record.insert("review".into(), true.into());
        }
        if target.contains_key("uriEnv") {
            copy(&mut record, &["uriEnv", "tlsNamed"]);
        }
        record
    }

    fn down_message(&self, _: &Object, _: &str, _: &Opened) -> String {
        "the call service is not answering".to_owned()
    }

    fn back_message(&self) -> &'static str {
        "the call service is back"
    }

    /// Those of every rule, and a rule that names a command of the transport list, which loads but never allows
    /// anything.
    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        let allow = allow_of(target);
        let block = read_block(target.get("block")).unwrap_or_default();
        let sample = |sample: &[String], rule: &str, _: usize| {
            if sample.is_empty() {
                let rule = String::new();
                return Decision::Allowed { rule, trace: None };
            }
            let one = json!({ "allow": [rule] });
            let target = one.as_object().cloned().unwrap_or_default();
            self.decide(&target, &sample.join(" ").into(), &Env::new()).ruled
        };
        let rules = match &allow {
            Allow::Rules(rules) => rules.as_slice(),
            Allow::Any => &[],
        };
        let regexes = rules.iter().enumerate().filter_map(|(i, rule)| {
            let needs = words::regex_rule_needs(rule)?;
            Some(format!("allow[{i}]: this rule never allows anything: {needs}"))
        });
        let (mut first, others): (Vec<String>, Vec<String>) = block_warnings_with(&allow, &block, word_tokens)
            .into_iter()
            .partition(|w| w.starts_with("block["));
        first.extend(
            block
                .iter()
                .enumerate()
                .flat_map(|(i, rule)| own_block_warnings(i, rule)),
        );
        first.sort_by_key(|w| index_of(w));
        let mut rest = allow_warnings(&allow);
        rest.extend(field_warnings(&allow, sample));
        rest.extend(regexes);
        rest.extend(others);
        rest.sort_by_key(|w| index_of(w));
        first.extend(rest);
        Some(first)
    }

    /// The rules in order: a rule that matches but leaves a closed thing unnamed is passed over, and with no rule that
    /// allows the command, a fixed refusal (never reviewed) comes before "not on the allowlist".
    fn decide(&self, target: &Object, input: &Value, _: &Env) -> Decided {
        let given = match words::read_command(input) {
            Ok(given) => given,
            Err(error) => {
                let trace = trace_when_marking(|| reader_trace(&error));
                let mut decided = Decided::from(error);
                if let Decision::Refused(refused) = &mut decided.ruled {
                    refused.trace = trace;
                }
                return decided;
            }
        };
        let normal = words::normalize_words(&given);
        // A list that the session file holds in another form: nothing is allowed.
        let block = match read_block(target.get("block")) {
            Ok(block) => block,
            Err(error) => return Decided::from(AllowError::new(error.clone(), error)),
        };
        if let Some(blocked) = block_refusal(&normal, &block) {
            return blocked.into();
        }
        let allow = match Allow::read(target.get("allow").unwrap_or(&Value::Null)) {
            Ok(allow) => allow,
            Err(error) => return Decided::from(AllowError::new(error.clone(), error)),
        };
        let check = |args: &[String], named: &[bool], _: Option<&str>| words::command_refusal(&given, args, named);
        let ruled = decide_named_with(&normal, &allow, check, words::match_command_named);
        let sent = match &ruled {
            Decision::Allowed { .. } => true,
            Decision::Refused(refused) => refused.unmatched,
        };
        let mut decided = Decided::from(ruled);
        decided.argv = sent.then_some(normal);
        decided
    }

    fn agent_section(&self, target: &Object) -> String {
        let name = shown(target, "name");
        let description = if truthy(target, "description") {
            format!(" - {}", shown(target, "description"))
        } else {
            String::new()
        };
        let allow = allow_of(target);
        let named = target.get("allow") != Some(&"any".into());
        let mut lines = vec![
            format!("### redis target `{name}`{description}"),
            String::new(),
            format!(
                "- Tool: `redis_command` with `target: \"{name}\"`. Give one command as plain words, for example `GET user:42`. The user fixed the server, the database and the credential."
            ),
            format!("- Allowed commands: {}", describe_allow(&allow)),
        ];
        let block = read_block(target.get("block")).unwrap_or_default();
        if !block.is_empty() {
            let blocked = describe_block(&block);
            lines.push(format!(
                "- Blocked commands: {blocked} (refused whatever is allowed, and never sent to a reviewer)"
            ));
        }
        if named {
            lines.push("- The command name, and the subcommand of CONFIG, CLIENT, ACL, CLUSTER and the like, are compared without regard to the case of the letters a to z; every other word exactly. `*` matches one word that does not start with \"-\", `...` the rest, and a star inside a word is literal.".to_owned());
        }
        lines.push(
            if named {
                "- A word may hold letters, digits and `_ @ % + = : , . / - * ? [ ] { } ! ~ ^ $ # & ( ) < > |`; a value with a space cannot be sent. A word that a rule names as it is written may hold other characters too, but no control character; a word rule cannot write a space character other than the space (U+00A0, U+1680, U+2000 to U+200A, U+2028, U+2029, U+202F, U+205F, U+3000, U+FEFF), so only a regex rule can name a word that holds one."
            } else {
                "- A word may hold letters, digits and `_ @ % + = : , . / - * ? [ ] { } ! ~ ^ $ # & ( ) < > |`; a value with a space, a quote or a backslash cannot be sent."
            }
            .to_owned(),
        );
        let refused = if named {
            "Refused unless a rule names the word (the command name, the subcommand too for CONFIG, ACL, CLIENT and CLUSTER, BLOCK too for XREAD, the argument too for CONFIG GET); `*`, `...` and a part of a regex that does not write the word name nothing"
        } else {
            "Refused on this target"
        };
        lines.push(format!("- {refused}: scripts and functions (EVAL, FCALL, FUNCTION, SCRIPT, TFCALL, TFUNCTION), MODULE, DEBUG, commands that change the whole server (FLUSHALL, FLUSHDB, SHUTDOWN, SAVE, RESTORE, replication), commands that block or never return (MONITOR, SUBSCRIBE, blocking pops, XREAD with BLOCK, WAIT), connection commands (AUTH, HELLO, SELECT, MULTI and the like), CONFIG, ACL, CLIENT and CLUSTER except their read-only forms, and CONFIG GET with a pattern (`*`, `?`, `[`) or with a name that holds `pass`, `auth` or `masteruser`, because those return credentials."));
        lines.push("- Never allowed, whatever the rules say: SYNC, PSYNC, CLIENT REPLY OFF and SKIP, and REPLCONF ACK and GETACK, because ksproxy reads one reply to each command and the server sends none that it can read to these.".to_owned());
        lines.push("- The reply is shown as the usual client shows it: strings in double quotes with special characters escaped, (integer) N, (nil), numbered lists.".to_owned());
        if truthy(target, "review") {
            lines.push(shared::REVIEWED.to_owned());
        }
        lines.join("\n")
    }

    fn cut_hint(&self) -> Option<&'static str> {
        Some("SCAN with COUNT, or a narrower key pattern")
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
        Box::pin(run(target, decided, ctx))
    }

    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        Box::pin(check(ctx))
    }
}
