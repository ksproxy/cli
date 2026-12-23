//! src/kinds/mcp/index.js: the mcp kind, an MCP server that ksproxy start runs (command, over stdio) or reaches (url,
//! over HTTP) with the credential it holds. Here: what a target is, what a call may do, and what is said of it.

use crate::oauth_http::MIN_HIDDEN;
use crate::oauth_http::is_scope_name;
use crate::params::search_params;
use crate::pin::pin_problem;
use crate::rules::{check_mcp_allow, check_mcp_block, check_pinned, decide_call, describe_rules, sorted_json};
use ksp_base::allowlist::{Decision, Refused};
use ksp_base::checks::{
    Checked, InventoryError, LOADER_PREFIXES, address_findings, check_header_fields, check_integer, check_keys,
    check_program, check_secret_variable, header_warnings, plain_http_warnings, secret_strength, shown_address,
    text_holds_secret,
};
use ksp_base::http::auth::{Auth, auth_problem, encoded_forms, secret_headers_problem, trimmed_forms};
use ksp_base::http::hide::hide_secrets;
use ksp_base::shared::{echo_forms, json_body_forms};
use ksp_base::text::clip;
use ksp_base::traits::{Decided, Secrets};
use ksp_base::{Env, Object, exec, js};
use serde_json::{Map, Value, json};

const MCP_KEYS: [&str; 18] = [
    "name",
    "description",
    "allow",
    "block",
    "review",
    "command",
    "env",
    "url",
    "login",
    "tokenEnv",
    "userEnv",
    "scopes",
    "callbackPort",
    "headers",
    "secretHeaders",
    "arguments",
    "timeoutSeconds",
    "pingTimeoutSeconds",
];
const REMOTE_KEYS: [&str; 8] = [
    "login",
    "tokenEnv",
    "userEnv",
    "scopes",
    "callbackPort",
    "headers",
    "secretHeaders",
    "pingTimeoutSeconds",
];
const LOGINS: [&str; 4] = ["none", "token", "basic", "oauth"];
const WHOLE_COMMAND: &str = "the command is written whole to session.json and the log, so put the secret in env with { \"from\": \"secret\", \"key\": NAME }";
const PATH_WHY: &str = "the log and session.json show it as [hidden], but the inventory file holds it as written";
const QUERY_WHY: &str = "the log and session.json hold the origin and the path only, and answers hide its value when it has 8 characters or more, but the inventory file holds it as written; give the secret through login \"token\" or \"basic\" with credentials.token, which start holds and hides";
const HOLD_IT: &str = "write { \"from\": \"secret\", \"key\": NAME } so that start holds it and hides it";
const MAX_WORDS: usize = 50;
const MAX_WORD_BYTES: usize = 1024;
const MAX_ENV: usize = 50;
const MAX_VALUE_BYTES: usize = 4096;
const CACHE_VARIABLES: [&str; 3] = ["XDG_CACHE_HOME", "UV_CACHE_DIR", "npm_config_cache"];
const TAIL_CHARS: usize = 500;

fn fail<T>(text: String) -> Checked<T> {
    Err(InventoryError(text))
}

fn control(text: &str) -> bool {
    text.bytes().any(|b| b < 0x20 || b == 0x7f)
}

/// A field of a target that is a text, or "".
fn text_of<'a>(target: &'a Object, key: &str) -> &'a str {
    target.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn name_of(target: &Object) -> String {
    target.get("name").map_or_else(|| "undefined".to_owned(), js::to_text)
}

/// The command of a local server: the program, checked as the command kind checks its program, then its words. A runner
/// that downloads a package must pin it.
fn check_command(value: &Value, place: &str) -> Checked<Vec<String>> {
    let words = value.as_array().filter(|words| (1..=MAX_WORDS).contains(&words.len()));
    let words: Option<Vec<&str>> = words.and_then(|words| words.iter().map(Value::as_str).collect());
    let Some(words) = words.filter(|words| words.iter().all(|w| w.len() <= MAX_WORD_BYTES && !control(w))) else {
        return fail(format!(
            "{place}: command: must be a list of 1 to {MAX_WORDS} words, the program and its arguments, each at most {MAX_WORD_BYTES} bytes and without control characters"
        ));
    };
    let mut argv: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
    if let Some(program) = argv.first_mut() {
        *program = check_program(&Value::String(program.clone()), &format!("{place}: command[0]"))?;
    }
    match pin_problem(&argv) {
        Some(problem) => fail(format!("{place}: command: {problem}")),
        None => Ok(argv),
    }
}

/// `^[A-Za-z_][A-Za-z0-9_]{0,127}$`.
fn is_variable(name: &str) -> bool {
    (1..=128).contains(&name.len())
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The variables of a local server: each a plain text, or {"fromEnv": NAME}, a variable of start read as a secret.
fn check_server_env(value: Option<&Value>, place: &str) -> Checked<Object> {
    let Some(value) = value else { return Ok(Object::new()) };
    let Some(variables) = value.as_object().filter(|variables| variables.len() <= MAX_ENV) else {
        return fail(format!(
            "{place}: env: must be an object of at most {MAX_ENV} variables, each a text or {{ \"from\": \"secret\", \"key\": NAME }}"
        ));
    };
    let mut out = Object::new();
    for (name, source) in variables {
        let at = format!("{place}: env[{}]", js::stringify(&clip(name, 64).into()));
        if !is_variable(name) {
            return fail(format!(
                "{at}: must be the name of an environment variable: letters, digits and \"_\", not starting with a digit"
            ));
        }
        if LOADER_PREFIXES.iter().any(|prefix| name.starts_with(prefix)) {
            return fail(format!(
                "{at}: {name} changes how programs are loaded; name another variable"
            ));
        }
        if let Value::String(text) = source {
            if text.len() > MAX_VALUE_BYTES || control(text) {
                return fail(format!(
                    "{at}: a text value is at most {MAX_VALUE_BYTES} bytes, without control characters"
                ));
            }
            out.insert(name.clone(), source.clone());
            continue;
        }
        let from = source
            .as_object()
            .filter(|source| source.len() == 1)
            .and_then(|source| source.get("fromEnv"));
        let Some(from) = from else {
            return fail(format!(
                "{at}: must be a text or {{ \"from\": \"secret\", \"key\": NAME }}"
            ));
        };
        let from = check_secret_variable(from, &format!("{at}.fromEnv"), "the secret")?;
        out.insert(name.clone(), json!({ "fromEnv": from }));
    }
    Ok(out)
}

/// The URL of a remote server: http or https; no user, password or fragment.
fn check_url(value: &Value, place: &str) -> Checked<String> {
    let Some(url) = js::url::parse(&js::to_text(value)) else {
        return fail(format!("{place}: url: must be a URL"));
    };
    if !matches!(url.protocol().as_str(), "https:" | "http:") {
        return fail(format!("{place}: url: must use http or https"));
    }
    if [url.username(), url.password(), url.hash()]
        .iter()
        .any(|part| !part.is_empty())
    {
        return fail(format!(
            "{place}: url: must not contain a user name, a password or a fragment"
        ));
    }
    Ok(url.href())
}

/// The scopes of a browser login: 1 to 64 scope names, or null when left out.
fn check_scopes(value: Option<&Value>, place: &str) -> Checked<Value> {
    let Some(value) = value else { return Ok(Value::Null) };
    let scope = |name: &Value| name.as_str().is_some_and(is_scope_name);
    let fits = value
        .as_array()
        .is_some_and(|names| (1..=64).contains(&names.len()) && names.iter().all(scope));
    if !fits {
        return fail(format!(
            "{place}: scopes: must be a list of 1 to 64 scope names, each 1 to 128 characters without spaces, double quotes or backslashes"
        ));
    }
    Ok(value.clone())
}

/// The login of a remote server: none, token, basic or oauth, and its fields, put into `out`.
fn check_login(entry: &Object, place: &str, out: &mut Object) -> Checked<()> {
    let login = entry
        .get("login")
        .filter(|login| !login.is_null())
        .map_or(Some("none"), Value::as_str);
    let Some(login) = login.filter(|login| LOGINS.contains(login)) else {
        return fail(format!(
            "{place}: login: must be \"none\", \"token\", \"basic\" or \"oauth\""
        ));
    };
    out.insert("login".into(), login.into());
    if login == "oauth" {
        if let Some(key) = ["tokenEnv", "userEnv"].into_iter().find(|key| entry.contains_key(*key)) {
            return fail(format!("{place}: {key}: is not used with login \"oauth\""));
        }
        let scopes = check_scopes(entry.get("scopes"), place)?;
        let port = entry.get("callbackPort");
        let port = check_integer(port, Value::Null, 1024, 65535, &format!("{place}: callbackPort"))?;
        out.insert("tokenEnv".into(), Value::Null);
        out.insert("userEnv".into(), Value::Null);
        out.insert("scopes".into(), scopes);
        out.insert("callbackPort".into(), port);
        return Ok(());
    }
    if let Some(key) = ["scopes", "callbackPort"]
        .into_iter()
        .find(|key| entry.contains_key(*key))
    {
        return fail(format!("{place}: {key}: goes only with login \"oauth\""));
    }
    let variable = |key: &str, holds: &str| {
        let check = |value| check_secret_variable(value, &format!("{place}: {key}"), holds);
        entry.get(key).map(check).transpose()
    };
    let token = variable("tokenEnv", "the token")?;
    let user = variable("userEnv", "the user name")?;
    if login != "none" && token.is_none() {
        return fail(format!("{place}: login \"{login}\" needs credentials.token"));
    }
    if login == "none" && token.is_some() {
        return fail(format!("{place}: tokenEnv needs login \"token\" or \"basic\""));
    }
    if (login == "basic") != user.is_some() {
        return fail(format!(
            "{place}: userEnv goes with login \"basic\", and login \"basic\" needs it"
        ));
    }
    out.insert("tokenEnv".into(), token.into());
    out.insert("userEnv".into(), user.into());
    Ok(())
}

/// The target of an inventory entry.
pub fn validate(entry: &Object, place: &str) -> Checked<Object> {
    check_keys(entry, &MCP_KEYS, place)?;
    if entry.contains_key("review") {
        return fail(format!(
            "{place}: review: is not supported for mcp targets in this version"
        ));
    }
    let local = entry.contains_key("command");
    if local == entry.contains_key("url") {
        return fail(format!(
            "{place}: give exactly one of command (a local MCP server) and url (a remote one)"
        ));
    }
    let mut target = Object::new();
    target.insert("kind".into(), "mcp".into());
    if let Some(name) = entry.get("name") {
        target.insert("name".into(), name.clone());
    }
    let description = entry.get("description").filter(|description| !description.is_null());
    target.insert("description".into(), description.cloned().unwrap_or_else(|| "".into()));
    target.insert("allow".into(), check_mcp_allow(entry, place)?.into());
    target.insert("block".into(), check_mcp_block(entry, place)?.into());
    target.insert("arguments".into(), check_pinned(entry.get("arguments"), place)?.into());
    let seconds = entry.get("timeoutSeconds");
    let seconds = check_integer(seconds, 60.into(), 1, 600, &format!("{place}: timeoutSeconds"))?;
    target.insert("timeoutSeconds".into(), seconds);
    if local {
        if let Some(key) = REMOTE_KEYS.into_iter().find(|key| entry.contains_key(*key)) {
            return fail(format!("{place}: {key}: is only for a remote MCP server (url)"));
        }
        let command = entry.get("command").unwrap_or(&Value::Null);
        target.insert("command".into(), check_command(command, place)?.into());
        target.insert("env".into(), check_server_env(entry.get("env"), place)?.into());
        return Ok(target);
    }
    if entry.contains_key("env") {
        return fail(format!("{place}: env: is only for a local MCP server (command)"));
    }
    let ping = entry.get("pingTimeoutSeconds");
    let at = format!("{place}: pingTimeoutSeconds");
    let ping = ping
        .map(|ping| check_integer(Some(ping), Value::Null, 1, 60, &at))
        .transpose()?;
    let url = entry.get("url").unwrap_or(&Value::Null);
    target.insert("url".into(), check_url(url, place)?.into());
    check_login(entry, place, &mut target)?;
    target.extend(check_header_fields(entry, place, true)?);
    if let Some(ping) = ping {
        target.insert("pingTimeoutSeconds".into(), ping);
    }
    Ok(target)
}

/// The decision on one call. A target that was edited so that Node throws is refused with the text of the error.
pub fn decide(target: &Object, input: &Value) -> Decided {
    let decision = decide_call(target, input).unwrap_or_else(|thrown| {
        Decision::Refused(Refused {
            reason: thrown.clone(),
            short: thrown,
            unmatched: false,
            blocked: false,
            needs: None,
            trace: None,
        })
    });
    decision.into()
}

/// The names of a field of a target that is an object.
fn keys_of(target: &Object, key: &str) -> Option<Vec<Value>> {
    let object = target.get(key)?.as_object()?;
    Some(object.keys().map(|name| name.as_str().into()).collect())
}

/// The address of a remote target as the record and the lines show it. A validated target has a URL; for what is none,
/// where Node throws, nothing of it is shown.
fn shown(url: &str) -> String {
    shown_address(url).unwrap_or_default()
}

/// The server part of a record of a remote target.
fn remote_record(target: &Object, record: &mut Object) {
    let field = |key: &str| target.get(key).cloned().unwrap_or_default();
    record.insert("url".into(), shown(text_of(target, "url")).into());
    record.insert("login".into(), field("login"));
    let own: &[&str] = if text_of(target, "login") == "oauth" {
        &["scopes"]
    } else {
        &["tokenEnv", "userEnv"]
    };
    for key in own {
        record.insert((*key).into(), field(key));
    }
    for key in ["headers", "secretHeaders"] {
        if let Some(names) = keys_of(target, key) {
            record.insert(key.into(), names.into());
        }
    }
    if let Some(ping) = target.get("pingTimeoutSeconds") {
        record.insert("pingTimeoutSeconds".into(), ping.clone());
    }
}

fn block_of(target: &Object) -> &[Value] {
    target.get("block").and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn list_of<'a>(target: &'a Object, key: &str) -> &'a [Value] {
    target.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// The record of an opened target, with the names of the exported tools.
pub fn record_of(target: &Object, tool_names: &[String]) -> Object {
    let mut record = Object::new();
    let put = |record: &mut Object, key: &str| {
        if let Some(value) = target.get(key) {
            record.insert(key.into(), value.clone());
        }
    };
    record.insert("kind".into(), "mcp".into());
    put(&mut record, "name");
    put(&mut record, "description");
    put(&mut record, "allow");
    if !block_of(target).is_empty() {
        put(&mut record, "block");
    }
    if target.contains_key("url") {
        remote_record(target, &mut record);
    } else {
        put(&mut record, "command");
    }
    put(&mut record, "arguments");
    put(&mut record, "timeoutSeconds");
    record.insert("tools".into(), tool_names.to_vec().into());
    record.insert("state".into(), "up".into());
    record
}

/// The section of AGENT.md for a target of the session.
pub fn agent_section(target: &Object) -> String {
    let name = name_of(target);
    let tools: Vec<String> = list_of(target, "tools")
        .iter()
        .map(|tool| format!("`{name}__{}`", js::to_text(tool)))
        .collect();
    let pinned = target.get("arguments").and_then(Value::as_object);
    let pinned: Vec<String> = pinned
        .into_iter()
        .flat_map(|pinned| pinned.keys().map(|key| format!("`{key}`")))
        .collect();
    let description = target
        .get("description")
        .filter(|description| js::is_truthy(description));
    let description = description.map_or_else(String::new, |d| format!(" - {}", js::to_text(d)));
    let described = |rules: &[Value]| describe_rules(rules).unwrap_or_default();
    let mut lines = vec![
        format!("### MCP server `{name}`{description}"),
        String::new(),
        if tools.is_empty() {
            "- No tool of this server is in your tool list.".to_owned()
        } else {
            format!(
                "- Its allowed tools are in your tool list as `{name}__TOOL`: {}. Call them as you would call the server itself.",
                tools.join(", ")
            )
        },
        format!("- Allowed tools: {}", described(list_of(target, "allow"))),
    ];
    if !block_of(target).is_empty() {
        lines.push(format!(
            "- Blocked tools: {} (refused whatever is allowed, and never sent to a reviewer)",
            described(block_of(target))
        ));
    }
    if !pinned.is_empty() {
        lines.push(format!(
            "- The user fixed these arguments, which ksproxy adds to every call: {}. Leave them out.",
            pinned.join(", ")
        ));
    }
    lines.push("- A rule on an argument that holds a query (JQL, CQL or a search text) does not limit what the query reads: the user's account limits the data.".to_owned());
    let seconds = target
        .get("timeoutSeconds")
        .map_or_else(|| "undefined".to_owned(), js::to_text);
    lines.push(format!(
        "- Answers are text: an image or a binary part is named, not shown. A call stops after {seconds} seconds."
    ));
    lines.join("\n")
}

/// The UP line says where the target leads.
pub fn opening_message(target: &Object) -> String {
    if target.contains_key("url") {
        let login = match text_of(target, "login") {
            "token" => format!("token from {}", text_of(target, "tokenEnv")),
            "basic" => format!(
                "basic auth from {} and {}",
                text_of(target, "userEnv"),
                text_of(target, "tokenEnv")
            ),
            "oauth" => "browser login".to_owned(),
            _ => "no login".to_owned(),
        };
        return format!("{}, {login}", shown(text_of(target, "url")));
    }
    let words: Vec<String> = list_of(target, "command").iter().map(js::to_text).collect();
    let mut shown = words.clone();
    if let Some(program) = shown.first_mut() {
        *program = js::path::basename(program, None);
    }
    let count = target.get("env").and_then(Value::as_object).map_or(0, Map::len);
    let variables = if count == 1 { "variable" } else { "variables" };
    format!("{}, {count} {variables}", clip(&shown.join(" "), 120))
}

/// The auth of a remote target as the http engine knows it.
fn engine_auth(target: &Object) -> Option<Auth> {
    let field = |key: &str| text_of(target, key).to_owned();
    match text_of(target, "login") {
        "token" => Auth::of(&json!({ "bearerEnv": field("tokenEnv") })),
        "basic" => Auth::of(&json!({ "basicUserEnv": field("userEnv"), "basicPasswordEnv": field("tokenEnv") })),
        _ => None,
    }
}

/// The secretHeaders of a target as (header, variable).
fn secret_headers(target: &Object) -> Vec<(&str, &str)> {
    let headers = target.get("secretHeaders").and_then(Value::as_object);
    headers
        .into_iter()
        .flatten()
        .filter_map(|(name, variable)| Some((name.as_str(), variable.as_str()?)))
        .collect()
}

/// What open would refuse in these values, before it connects anywhere.
pub fn value_problem(target: &Object, secrets: &[(String, String)]) -> Option<String> {
    target.get("url")?;
    let secrets: Vec<(&str, &str)> = secrets.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    auth_problem(engine_auth(target).as_ref(), &secrets)
        .or_else(|| secret_headers_problem(&secret_headers(target), &secrets))
}

/// The variables of a list, each once.
fn once(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// The variables a target needs.
pub fn secrets(target: &Object) -> Secrets {
    let mut needs = Secrets::default();
    if target.contains_key("url") {
        let auth = engine_auth(target);
        let own = auth.as_ref().map_or_else(Vec::new, Auth::variables);
        if let Some(Auth::Basic { user_env, .. }) = &auth {
            needs.users = vec![user_env.clone()];
        }
        let headers = secret_headers(target)
            .into_iter()
            .map(|(_, variable)| variable.to_owned());
        needs.env = once(own.into_iter().chain(headers));
    } else {
        let env = target.get("env").and_then(Value::as_object);
        let from = env
            .into_iter()
            .flatten()
            .filter_map(|(_, value)| value.get("fromEnv")?.as_str());
        needs.env = once(from.map(str::to_owned));
    }
    needs
}

/// The values of the target's secretHeaders and their forms: as they are and trimmed, of any length; echoed and inside a
/// JSON text, each of `MIN_HIDDEN` characters or more. A browser login uses no text of its servers that holds one.
pub fn header_hidden(target: &Object, secrets: &[(String, String)]) -> Vec<String> {
    let values: Vec<&str> = secret_headers(target)
        .into_iter()
        .filter_map(|(_, variable)| secrets.iter().find(|(name, _)| name == variable))
        .map(|(_, value)| value.as_str())
        .collect();
    let mut own: Vec<String> = values.iter().map(|value| (*value).to_owned()).collect();
    own.extend(values.iter().flat_map(|value| trimmed_forms(value)));
    let echoed: Vec<String> = values.iter().flat_map(|value| echo_forms(value)).collect();
    let written: Vec<&str> = own.iter().chain(&echoed).map(String::as_str).collect();
    let in_json = json_body_forms(&written);
    let forms = echoed.into_iter().chain(in_json);
    own.extend(forms.filter(|text| text.chars().count() >= MIN_HIDDEN));
    once(own)
}

/// The forms a server may echo a secret in, where they differ from the value; `secrets` in the order the target names
/// them.
pub fn hidden_forms(target: &Object, secrets: &[(String, String)]) -> Vec<String> {
    let pairs: Vec<(&str, &str)> = secrets.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let values: Vec<&str> = pairs.iter().map(|(_, value)| *value).collect();
    let trimmed = || values.iter().flat_map(|value| trimmed_forms(value)).collect::<Vec<_>>();
    if target.contains_key("url") {
        let more = if target.contains_key("secretHeaders") {
            trimmed()
        } else {
            Vec::new()
        };
        return encoded_forms(engine_auth(target).as_ref(), &pairs, &more);
    }
    let own = trimmed();
    let all: Vec<&str> = values.iter().copied().chain(own.iter().map(String::as_str)).collect();
    let in_json = json_body_forms(&all);
    let echoed = values.iter().flat_map(|value| echo_forms(value));
    own.iter().cloned().chain(in_json).chain(echoed).collect()
}

/// The environment of a local server: PATH, HOME, LANG, LC_ALL and TMPDIR of start, the cache folders of uv and npm
/// when start has them, then the target's env. Nothing else.
pub fn server_env(target: &Object, env: &Env, secrets: &Env) -> Env {
    let caches = CACHE_VARIABLES
        .into_iter()
        .filter_map(|name| Some((name.to_owned(), env.get(name)?.clone())));
    let mut own: Env = caches.collect();
    for (name, value) in target.get("env").and_then(Value::as_object).into_iter().flatten() {
        let value = match value {
            Value::String(text) => Some(text.clone()),
            value => value
                .get("fromEnv")
                .and_then(Value::as_str)
                .and_then(|from| secrets.get(from))
                .cloned(),
        };
        match value {
            Some(value) => own.insert(name.clone(), value),
            None => own.remove(name),
        };
    }
    exec::minimal_env(env, &own, false)
}

/// `/TOKEN|PASSWORD|PASSWD|SECRET|KEY/i`.
fn secret_like_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["token", "password", "passwd", "secret", "key"]
        .iter()
        .any(|word| name.contains(word))
}

/// A URL with a user name and a password: `scheme://user:password@`.
fn holds_user_and_password(word: &str) -> bool {
    word.match_indices("://").any(|(at, _)| {
        let scheme = word.get(..at).unwrap_or_default().chars().rev();
        let mut scheme = scheme.take_while(|c| c.is_ascii_alphanumeric() || "+.-".contains(*c));
        let rest = word.get(at + 3..).unwrap_or_default();
        let end = rest.find(|c| "/?#@".contains(c) || js::is_space(c));
        let user = end.and_then(|end| Some((rest.get(..end)?, rest.get(end..)?)));
        scheme.any(|c| c.is_ascii_alphabetic())
            && user.is_some_and(|(user, after)| user.contains(':') && after.starts_with('@'))
    })
}

/// An option that looks like it gives a secret, its name before any =VALUE.
fn is_secret_option(word: &str) -> bool {
    let Some(rest) = word.strip_prefix('-') else {
        return false;
    };
    let name = rest.split('=').next().unwrap_or_default().to_ascii_lowercase();
    ["token", "passwd", "password", "secret", "apikey", "api-key", "api_key"]
        .iter()
        .any(|key| name.contains(key))
}

/// The name of a header line, `NAME: VALUE`.
fn header_line_name(value: &str) -> Option<&str> {
    let end = value
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .unwrap_or(value.len());
    let (name, rest) = (value.get(..end)?, value.get(end..)?);
    let rest = js::trim_start(rest).strip_prefix(':')?;
    (!name.is_empty() && !js::trim_start(rest).is_empty()).then_some(name)
}

fn is_secret_header(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["auth", "token", "secret", "key", "passwd", "password"]
        .iter()
        .any(|word| name.contains(word))
}

/// The name of a setting, `NAME=VALUE`.
fn setting_name(value: &str) -> Option<&str> {
    let (name, rest) = value.split_once('=')?;
    let fits = is_name(name) && rest.starts_with(|c| !matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'));
    fits.then_some(name)
}

/// `[A-Za-z_][A-Za-z0-9_]*`.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The warnings of a command whose words seem to hold a secret: each by its index, never the word.
fn command_warnings(command: &[Value]) -> Vec<String> {
    let warning = |word: &str| {
        if holds_user_and_password(word) {
            return Some("holds a URL with a user name and a password");
        }
        if is_secret_option(word) {
            return Some("looks like an option that gives a secret");
        }
        let value = match word.split_once('=') {
            Some((_, value)) if word.starts_with('-') => value,
            _ => word,
        };
        if header_line_name(value).is_some_and(is_secret_header) {
            return Some("looks like a header that gives a secret");
        }
        if setting_name(value).is_some_and(secret_like_name) {
            return Some("sets a variable whose name looks like a secret");
        }
        text_holds_secret(word).then_some("holds a text that looks like a secret")
    };
    let words = command.iter().enumerate();
    let warnings = words.filter_map(|(i, word)| Some((i, warning(word.as_str()?)?)));
    warnings
        .map(|(i, what)| format!("command[{i}]: {what}; {WHOLE_COMMAND}"))
        .collect()
}

/// `/key|token|secret|password|passwd|auth|sig/i`.
fn secret_query_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["key", "token", "secret", "password", "passwd", "auth", "sig"]
        .iter()
        .any(|word| name.contains(word))
}

/// The warnings of a url: each piece of its path and each value of its query that looks like a secret, and each query
/// name that looks like one, by its index, never the name or the value.
fn url_warnings(url: &str) -> Vec<String> {
    let found = once(address_findings(url).into_iter().map(|finding| finding.at));
    let paths = found.iter().filter(|at| at.starts_with("path"));
    let mut warnings: Vec<String> = paths
        .map(|at| format!("url.{at}: looks like a secret; {PATH_WHY}"))
        .collect();
    let search = js::url::parse(url).map_or_else(String::new, |url| url.search());
    for (i, (name, _)) in search_params(&search).iter().enumerate() {
        let what = if secret_query_name(name) {
            "its name"
        } else if found.contains(&format!("query[{i}]")) {
            "its value"
        } else {
            continue;
        };
        warnings.push(format!("url.query[{i}]: {what} looks like a secret; {QUERY_WHY}"));
    }
    warnings
}

/// The warnings of start and check.
pub fn rule_warnings(target: &Object) -> Vec<String> {
    let allow = list_of(target, "allow");
    let mut warnings = crate::rules::regex_warnings(allow, "allow").unwrap_or_default();
    warnings.extend(crate::rules::mcp_block_warnings(allow, block_of(target)).unwrap_or_default());
    if target.contains_key("url") {
        let url = text_of(target, "url");
        warnings.extend(url_warnings(url));
        warnings.extend(plain_http_warnings(url, "url"));
        warnings.extend(header_warnings(
            target.get("headers").and_then(Value::as_object),
            "headers",
        ));
        return warnings;
    }
    for (name, value) in target.get("env").and_then(Value::as_object).into_iter().flatten() {
        let Some(value) = value.as_str() else { continue };
        if secret_like_name(name) {
            warnings.push(format!(
                "env.{name}: holds a plain text, but its name looks like a secret; {HOLD_IT}"
            ));
        } else if secret_strength(name, value) == Some("strong") {
            warnings.push(format!(
                "env.{name}: holds a plain text that looks like a secret; {HOLD_IT}"
            ));
        }
    }
    warnings.extend(command_warnings(list_of(target, "command")));
    warnings
}

/// The last lines of the server's stderr as the terminal may show them: hidden again and each clipped.
pub fn tail_lines(lines: &[String], hidden: &[String]) -> Vec<String> {
    lines
        .iter()
        .map(|line| clip(&hide_secrets(line, hidden, true), TAIL_CHARS))
        .collect()
}

/// One value of a call as the audit keeps it.
fn audited_value(value: &Value) -> String {
    match value {
        Value::String(text) => clip(text, 500),
        other => clip(&sorted_json(other, 500), 500),
    }
}

/// The call as the audit keeps it: the tool name and at most 50 arguments, each value clipped.
pub fn audited_detail(call: &Value) -> Value {
    let arguments = call.get("arguments").and_then(Value::as_object).map(|arguments| {
        let first = arguments.iter().take(50);
        first
            .map(|(name, value)| (clip(name, 64), audited_value(value).into()))
            .collect::<Object>()
    });
    let tool = call.get("tool").and_then(Value::as_str).map(|tool| clip(tool, 128));
    json!({ "tool": tool, "arguments": arguments })
}

/// The text of a call in a log line, from what the audit keeps of it.
pub fn detail_text(recorded: &Object) -> String {
    let Some(tool) = recorded.get("tool").and_then(Value::as_str) else {
        return "(invalid)".to_owned();
    };
    match recorded.get("arguments") {
        Some(arguments @ Value::Object(object)) if !object.is_empty() => {
            format!("{tool} {}", sorted_json(arguments, 2000))
        }
        _ => tool.to_owned(),
    }
}

/// `ksproxy check mcp NAME TOOL [JSON]`: the words after the tool are one JSON object of arguments.
pub fn check_input(words: &[String]) -> Value {
    let Some((tool, rest)) = words.split_first() else {
        return json!({});
    };
    if rest.is_empty() {
        return json!({ "tool": tool });
    }
    let text = rest.join(" ");
    let arguments = js::parse(&text).unwrap_or(Value::String(text));
    json!({ "tool": tool, "arguments": arguments })
}

/// The exported tools of a target of the session as the agent's tool list names them.
pub fn list_fields(target: &Object) -> Object {
    let name = name_of(target);
    let tools = list_of(target, "tools").iter().filter_map(Value::as_str);
    let tools: Vec<Value> = tools.map(|tool| format!("{name}__{tool}").into()).collect();
    Object::from_iter([("tools".to_owned(), tools.into())])
}

#[cfg(test)]
mod tests;
