//! src/kinds/http/index.js: the custom http kind, a target that the user defines in the inventory. ksproxy start holds
//! the credential and sends the request through the http engine.

use crate::block::{block_field, block_lines, check_http_block, http_block_refusal, http_rule_warnings};
use crate::reach::host_answers;
use ksp_base::allowlist::{
    Allow, AllowError, Decision, Refused, describe_allow, is_regex_rule, reader_trace, trace_when_marking,
};
use ksp_base::block::read_block;
use ksp_base::checks::{
    Checked, InventoryError, address_hidden, address_warnings, check_allow, check_header_fields, check_keys,
    check_review, check_secret_variable, header_warnings, plain_http_warnings, shown_address,
};
use ksp_base::http::auth::{
    Auth, auth_header, auth_problem, encoded_forms, extra_headers, secret_headers_problem, trimmed_forms,
};
use ksp_base::http::header_name::{header_name_problem, header_name_warnings};
use ksp_base::http::matching::{Checked as Refusal, METHOD_OVERRIDES, decide_request, request_refusal, rule_endings};
use ksp_base::http::request::{BODY_WORD, Request, RequestOptions, read_request, review_words};
use ksp_base::http::rule::{ending_problem, rule_problem, split_rule};
use ksp_base::http::send::{Call, send, url_address, validate_base_url};
use ksp_base::shared::REVIEWED;
use ksp_base::spans::{Places, request_places};
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Checkup, Decided, Detail, Kind, Names, OpenCtx, OpenFailed, Opened, Performed, RecordCtx,
    Secrets, Tool, TunnelWay, ValidateCtx,
};
use ksp_base::{Env, Object, js, text};
use serde_json::{Value, json};

const HTTP_KEYS: [&str; 9] = [
    "name",
    "baseUrl",
    "auth",
    "description",
    "allow",
    "block",
    "review",
    "headers",
    "secretHeaders",
];
const AUTH_FORMS: [&[&str]; 4] = [
    &["bearerEnv"],
    &["basicUserEnv", "basicPasswordEnv"],
    &["headerName", "headerEnv"],
    &["scheme", "tokenEnv"],
];
const MAX_SCHEME: usize = 32;
/// What a warning for a secret in the address says is done with it.
pub(crate) const ADDRESS_WHY: &str = "the log, session.json and the answers show it as [hidden], but the inventory file holds it as written; a secret that must stay private belongs in a variable that the auth fields name";
pub(crate) const NOT_FOR_REVIEW: &str = "a request with a body is not sent to the reviewer, who cannot see the body";
const MAX_AUDITED_QUERY: usize = 1024;
/// The note on the query for the agent, shared with the kinds of the http engine.
pub(crate) const QUERY_NOTE: &str = "The query names `_method`, `x-http-method-override`, `x-method-override` and `x-http-method` are refused in any letter case, unless a rule names the exact name with `+query:NAME`. A reviewer and the log see the query.";
/// What +query: names on a target that refuses no body key, http and rabbitmq.
pub(crate) const OVERRIDE_NAMES_NOTE: &str = "`+query:NAME` names one of the method override names of the query, which are refused otherwise; no body key is refused, so a rule takes no `+key:`.";
/// How to narrow a call whose output was cut.
pub(crate) const PAGING_HINT: &str = "the API's own paging and filters (size, from, filter_path)";
/// The text of the inventory error for a word rule that is not a method and a path.
const RULE_FORM: &str = "an http rule is a method and a path, for example GET /api/search, and may end in +body to allow a JSON body and +query:NAME to name a query name";

static NAMES: Names = Names {
    key: "http",
    flag: Some("http"),
    label: "http",
    word: "http",
    noun: "http target",
    count_noun: "http target(s)",
};

static TOOL: Tool = Tool {
    name: "http_request",
    name_key: "target",
    detail_key: "request",
    detail: Detail::Object,
};

/// The endings of a rule, for the agent notes of every kind on the http engine, with what +key: and +query: name there.
pub(crate) fn endings_note(names: &str) -> String {
    format!(
        "A rule that ends in `+body` allows, and needs, a JSON body. {names} A method other than GET, HEAD, POST, PUT, DELETE and PATCH, and a body on GET or HEAD, need a rule that names the method."
    )
}

/// The text of a field of a target, as a template string writes it.
pub(crate) fn shown(target: &Object, key: &str) -> String {
    target.get(key).map_or_else(|| "undefined".to_owned(), js::to_text)
}

/// The address of a target as it is shown; an address that cannot be read is not shown at all.
pub(crate) fn address_of(target: &Object) -> String {
    shown_address(&shown(target, "baseUrl")).unwrap_or_else(|| "[hidden]".to_owned())
}

/// Whether the certificate is checked through a tunnel. For an address that cannot be read it is.
pub(crate) fn is_https(target: &Object) -> bool {
    js::url::parse(&shown(target, "baseUrl")).is_none_or(|url| url.protocol() == "https:")
}

/// The `auth` of a validated target or of a record; None without auth.
pub(crate) fn auth_of(target: &Object) -> Option<Auth> {
    target.get("auth").and_then(Auth::of)
}

/// The secrets of `secrets(target)`, as the pairs that the auth functions read, in the order of the names.
pub(crate) fn pairs<'a>(names: &'a [String], secrets: &'a Env) -> Vec<(&'a str, &'a str)> {
    let mut out: Vec<(&str, &str)> = Vec::new();
    for name in names {
        if let Some(value) = secrets.get(name)
            && !out.iter().any(|(known, _)| known == name)
        {
            out.push((name, value));
        }
    }
    let rest = secrets.iter().filter(|(name, _)| !names.contains(name));
    out.extend(rest.map(|(name, value)| (name.as_str(), value.as_str())));
    out
}

/// `authSecrets`: the variables that the auth names; the user name of basic auth is also in `users`, as it is no secret.
pub(crate) fn auth_secrets(auth: Option<&Auth>) -> Secrets {
    let users = match auth {
        Some(Auth::Basic { user_env, .. }) => vec![user_env.clone()],
        _ => Vec::new(),
    };
    Secrets {
        env: auth.map(Auth::variables).unwrap_or_default(),
        files: Vec::new(),
        users,
        optional_at_reconnect: Vec::new(),
    }
}

/// A refused call of the reader.
fn refused_by_reader(reason: String, short: String) -> Decided {
    let error = AllowError::new(reason, short);
    let trace = trace_when_marking(|| reader_trace(&error));
    let mut decided = Decided::from(error);
    if let Decision::Refused(Refused { trace: place, .. }) = &mut decided.ruled {
        *place = trace;
    }
    decided
}

/// A list of the session file in another form: nothing is allowed.
fn refused_target(error: String) -> Decided {
    Decided::from(AllowError::new(error.clone(), error))
}

/// The check of a kind beyond that of the reader, with the rule that names the words.
pub(crate) type FixedCheck = dyn Fn(&Request, &[bool], Option<&ksp_base::http::rule::Split>) -> Option<Refusal>;

/// `decide` of every kind on the http engine: the reader, the block list, the rules with their checks, and what the
/// reviewer is sent.
pub(crate) fn decide_call(target: &Object, input: &Value, options: RequestOptions, fixed: &FixedCheck) -> Decided {
    let request = match read_request(input, options) {
        Ok(request) => request,
        Err(refusal) => return refused_by_reader(refusal.reason, refusal.short),
    };
    let block = match read_block(target.get("block")) {
        Ok(block) => block,
        Err(error) => return refused_target(error),
    };
    if let Some(blocked) = http_block_refusal(&request, &block, options) {
        return blocked.into();
    }
    let allow = match Allow::read(target.get("allow").unwrap_or(&Value::Null)) {
        Ok(allow) => allow,
        Err(error) => return refused_target(error),
    };
    let check = |one: &Request, _: &[String], named: &[bool], rule: Option<&str>| {
        let endings = rule_endings(rule, options);
        let queries = endings.as_ref().map_or(&[][..], |split| split.queries.as_slice());
        request_refusal(one, named, queries).or_else(|| fixed(one, named, endings.as_ref()))
    };
    let decision = decide_request(&request, &allow, &check, options);
    // A refusal of a check, as the reader's, carries no words and never reaches a reviewer.
    if matches!(&decision, Decision::Refused(refused) if !refused.unmatched) {
        return decision.into();
    }
    let not_reviewed = (!decision.is_allowed() && request.body.is_some()).then(|| NOT_FOR_REVIEW.to_owned());
    let mut decided = Decided::from(decision);
    decided.argv = Some(review_words(&request));
    decided.not_reviewed = not_reviewed;
    decided
}

/// The query as the audit entry keeps it: encoded as it would be sent, a value of another type as (invalid), clipped.
fn audited_query(query: &Value) -> String {
    let Some(query) = query.as_object() else {
        return "(invalid)".to_owned();
    };
    let pairs: Vec<String> = js::object_order(query.clone())
        .iter()
        .map(|(name, value)| {
            let value = match value {
                Value::String(_) | Value::Number(_) | Value::Bool(_) => js::to_text(value),
                _ => "(invalid)".to_owned(),
            };
            format!("{}={}", js::encode_form(name), js::encode_form(&value))
        })
        .collect();
    text::clip(&pairs.join("&"), MAX_AUDITED_QUERY)
}

/// The request as the audit entry records it: the method, the path, the query when one was given, and whether a body was
/// sent. Never the body or a header.
pub(crate) fn audited(detail: &Value) -> Value {
    let text_of = |key: &str, max: usize| {
        detail
            .get(key)
            .and_then(Value::as_str)
            .map_or(Value::Null, |t| text::clip(t, max).into())
    };
    let mut out = Object::new();
    out.insert("method".into(), text_of("method", 20));
    out.insert("path".into(), text_of("path", 512));
    if let Some(query) = detail.get("query") {
        out.insert("query".into(), audited_query(query).into());
    }
    out.insert("body".into(), detail.get("body").is_some().into());
    out.into()
}

pub(crate) fn detail_text(recorded: &Object) -> String {
    let text = |key: &str| recorded.get(key).and_then(Value::as_str);
    let (Some(method), Some(path)) = (text("method"), text("path")) else {
        return "(invalid)".to_owned();
    };
    let query = text("query").filter(|q| !q.is_empty());
    let query = query.map_or_else(String::new, |q| format!("?{q}"));
    let body = if recorded.get("body") == Some(&Value::Bool(true)) {
        format!(" {BODY_WORD}")
    } else {
        String::new()
    };
    format!("{method} {path}{query}{body}")
}

/// The places of the words of a request in the request as the log shows it.
pub(crate) fn word_places(input: &Value) -> Option<Places> {
    let method = input.get("method")?.as_str()?;
    let path = input.get("path")?.as_str()?;
    let shown = audited(input);
    let shown = shown.as_object()?;
    Some(request_places(
        method,
        path,
        input.get("body").is_some(),
        &detail_text(shown),
    ))
}

/// `ksproxy check NAME METHOD PATH [+body]`: the words as the request the tool would get.
pub(crate) fn check_input(words: &[String]) -> Value {
    let mut out = Object::new();
    let mut words = words.iter();
    for key in ["method", "path"] {
        if let Some(word) = words.next() {
            out.insert(key.into(), word.as_str().into());
        }
    }
    let more: Vec<&str> = words.map(String::as_str).collect();
    if !more.is_empty() {
        let rest = more.join(" ");
        let body = if rest == BODY_WORD { json!({}) } else { rest.into() };
        out.insert("body".into(), body);
    }
    out.into()
}

pub(crate) fn definition_of(name: &str, description: &str) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "required": ["target", "method", "path"],
            "additionalProperties": false,
            "properties": {
                "target": { "type": "string", "description": "Target name from list_targets" },
                "method": { "type": "string", "pattern": "^[A-Za-z]{1,20}$", "description": "GET, HEAD, POST, PUT, DELETE or PATCH, or another method that a rule names" },
                "path": { "type": "string", "description": "The path under the target's base URL, starting with \"/\", without a query or fragment" },
                "query": {
                    "type": "object",
                    "description": "Query parameters, each a string, a number or true or false",
                    "additionalProperties": { "type": ["string", "number", "boolean"] },
                },
                "body": { "type": ["object", "array"], "description": "A JSON body, only for a request that a rule ending in +body allows" },
                "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 600, "default": 60 },
            },
        },
    })
}

/// The text of an `allow` for the agent notes; a list in another form is shown as empty, as nothing is allowed then.
pub(crate) fn allow_of(target: &Object) -> Allow {
    Allow::read(target.get("allow").unwrap_or(&Value::Null)).unwrap_or_else(|_| Allow::Rules(Vec::new()))
}

/// `open` of every kind on the http engine: the secrets can be used, or the target is skipped. Nothing is connected.
pub(crate) fn opened_or_failed(target: &Object, problem: Option<String>) -> Result<Opened, OpenFailed> {
    match problem {
        Some(error) => Err(OpenFailed {
            error,
            gave_secret: None,
        }),
        None => Ok(Opened {
            target: target.clone(),
            extras: Object::new(),
            held: None,
            warn: None,
            notes: Vec::new(),
            unused_secrets: Vec::new(),
            tunnel: None,
        }),
    }
}

/// The names of `auth` in one of its three forms, or an error. Gives the keys in a fixed order, or null without auth.
fn check_auth(auth: Option<&Value>, place: &str) -> Checked<Value> {
    let Some(auth) = auth else {
        return Ok(Value::Null);
    };
    let at = format!("{place}: auth");
    let form = auth.as_object().and_then(|auth| {
        AUTH_FORMS
            .iter()
            .find(|form| form.len() == auth.len() && form.iter().all(|key| auth.contains_key(*key)))
            .map(|form| (*form, auth))
    });
    let Some((form, auth)) = form else {
        return Err(InventoryError(format!(
            "{at}: must be {{\"bearerEnv\": NAME}}, {{\"basicUserEnv\": NAME, \"basicPasswordEnv\": NAME}}, {{\"headerName\": HEADER, \"headerEnv\": NAME}} or {{\"scheme\": SCHEME, \"tokenEnv\": NAME}}"
        )));
    };
    if form.first() == Some(&"scheme") {
        check_scheme(auth.get("scheme"), &at)?;
    }
    if form.first() == Some(&"headerName")
        && let Some(problem) = auth.get("headerName").and_then(header_name_problem)
    {
        return Err(InventoryError(format!("{at}.headerName: {problem}")));
    }
    let mut out = Object::new();
    for key in form {
        let value = auth.get(*key).cloned().unwrap_or(Value::Null);
        if let Some(holds) = holds(key) {
            check_secret_variable(&value, &format!("{at}.{key}"), holds)?;
        }
        out.insert((*key).to_owned(), value);
    }
    Ok(out.into())
}

fn holds(key: &str) -> Option<&'static str> {
    match key {
        "bearerEnv" => Some("the token"),
        "basicUserEnv" => Some("the user name"),
        "basicPasswordEnv" => Some("the password"),
        "headerEnv" => Some("the header value"),
        "tokenEnv" => Some("the key"),
        _ => None,
    }
}

/// The scheme of the scheme form: letters and "-", then, when the service wants it, one space and name= ("Token token=").
fn is_scheme(scheme: &str) -> bool {
    let word = |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-');
    if scheme.is_empty() {
        return true;
    }
    match scheme.split_once(' ') {
        None => word(scheme),
        Some((first, name)) => word(first) && name.strip_suffix('=').is_some_and(word),
    }
}

fn check_scheme(scheme: Option<&Value>, at: &str) -> Checked<()> {
    let scheme = scheme.and_then(Value::as_str);
    let first = scheme.map_or("", |s| s.split(' ').next().unwrap_or_default());
    // The words that are refused with their own text, as Node writes it.
    let used = match js::lower(first).as_str() {
        "bearer" => Some("is sent by \"bearerEnv\": use auth {\"bearerEnv\": NAME}"),
        "basic" => Some(
            "is sent by \"basicUserEnv\" and \"basicPasswordEnv\": use auth {\"basicUserEnv\": NAME, \"basicPasswordEnv\": NAME}",
        ),
        "constructor" => Some("function Object() { [native code] }"),
        "__proto__" => Some("[object Object]"),
        _ => None,
    };
    if let Some(used) = used {
        return Err(InventoryError(format!("{at}.scheme: {first} {used}")));
    }
    if !scheme.is_some_and(|s| js::len(s) <= MAX_SCHEME && is_scheme(s)) {
        return Err(InventoryError(format!(
            "{at}.scheme: must be letters and \"-\", at most 32 characters, and then, when the service wants it, one space and name= (Token token=); \"\" sends the key alone"
        )));
    }
    Ok(())
}

/// A word rule of an http target is a request line: METHOD /path and its endings.
fn check_rules(allow: &Allow, place: &str) -> Checked<()> {
    let Allow::Rules(rules) = allow else {
        return Ok(());
    };
    let options = RequestOptions::default();
    for (i, rule) in rules.iter().enumerate() {
        if is_regex_rule(rule) {
            continue;
        }
        let problem = rule_problem(rule, RULE_FORM, options).or_else(|| {
            let split = split_rule(rule, options)?;
            let keys_text = "an http target refuses no key of the body, so a rule takes no +key:";
            ending_problem(&split, &|_| false, keys_text, &METHOD_OVERRIDES)
        });
        if let Some(problem) = problem {
            return Err(InventoryError(format!("{place}: allow[{i}]: {problem}")));
        }
    }
    Ok(())
}

/// A header name that auth gives may not be given in headers or secretHeaders too, in any letter case: the request would
/// carry the name twice.
fn same_header_name(auth: &Value, fields: &Object, place: &str) -> Checked<()> {
    let Some(name) = auth.get("headerName").and_then(Value::as_str).map(js::lower) else {
        return Ok(());
    };
    for field in ["secretHeaders", "headers"] {
        let twin = fields
            .get(field)
            .and_then(Value::as_object)
            .and_then(|given| given.keys().find(|other| js::lower(other) == name));
        if let Some(twin) = twin {
            return Err(InventoryError(format!(
                "{place}: {field}[\"{twin}\"]: the name is also given in auth.headerName; names that differ only in letter case are the same name"
            )));
        }
    }
    Ok(())
}

pub(crate) fn allow_value(allow: &Allow) -> Value {
    match allow {
        Allow::Any => "any".into(),
        Allow::Rules(rules) => rules.clone().into(),
    }
}

/// `description ?? ''`.
pub(crate) fn description_of(entry: &Object) -> Value {
    entry
        .get("description")
        .filter(|d| !d.is_null())
        .cloned()
        .unwrap_or_else(|| "".into())
}

fn auth_text(auth: Option<&Auth>) -> String {
    match auth {
        None => "no auth".to_owned(),
        Some(Auth::Bearer { token_env }) => format!("bearer token from {token_env}"),
        Some(Auth::Basic { user_env, password_env }) => format!("basic auth from {user_env} and {password_env}"),
        Some(Auth::Scheme { scheme, token_env }) => {
            let form = if scheme.is_empty() {
                "alone".to_owned()
            } else {
                format!("with scheme {scheme}")
            };
            format!("key {form} from {token_env}")
        }
        Some(Auth::Header { name, value_env }) => format!("header {name} from {value_env}"),
    }
}

fn keys_of(target: &Object, field: &str) -> Option<Value> {
    let object = target.get(field)?.as_object()?;
    Some(object.keys().cloned().collect::<Vec<_>>().into())
}

/// `perform` of every kind on the http engine: the request read again, and sent to the address of the opened target with
/// the given headers. The reply is never followed to another address. The error is never shown.
pub(crate) async fn send_call(
    ctx: CallCtx<'_>,
    options: RequestOptions,
    headers: &[(String, String)],
) -> Result<Performed, String> {
    let request = read_request(ctx.input, options).map_err(|refusal| refusal.reason)?;
    let call = Call {
        base_url: &shown(&ctx.opened.target, "baseUrl"),
        headers,
        request: &request,
        timeout: ctx.time_limit,
        max_bytes: ctx.max_bytes,
        stop: Some(ctx.stop),
        tunnel: ctx.opened.tunnel.as_deref(),
    };
    let sent = send(call).await.map_err(|refusal| refusal.reason)?;
    Ok(sent.performed)
}

/// The texts of an object field of the target, as names and values.
fn entries_of<'a>(target: &'a Object, field: &str) -> Vec<(&'a str, &'a str)> {
    let object = target.get(field).and_then(Value::as_object);
    object.map_or_else(Vec::new, |object| {
        object
            .iter()
            .filter_map(|(name, value)| Some((name.as_str(), value.as_str()?)))
            .collect()
    })
}

/// The custom http kind.
#[derive(Debug, Clone, Copy, Default)]
pub struct Http;

impl Kind for Http {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn definition(&self) -> Value {
        definition_of(
            "http_request",
            "Send one HTTP request to an http target the user opened. The user fixed the host and the credential; give the method and the path, and optionally a query and a JSON body. Each request is checked against the target's allowlist and logged.",
        )
    }

    fn tool_bullet(&self) -> &'static str {
        "- `http_request { target, method, path, query?, body?, timeout_seconds? }` - send one HTTP request to an http target."
    }

    fn audited_detail(&self, call: &Value) -> Option<Value> {
        Some(audited(call))
    }

    fn detail_text(&self, recorded: &Object) -> Option<String> {
        Some(detail_text(recorded))
    }

    fn sample(&self) -> Vec<Object> {
        let sample = json!({
            "name": "grafana",
            "baseUrl": "https://grafana.example.com",
            "auth": { "bearerEnv": "GRAFANA_TOKEN" },
            "description": "dashboards, read only",
            "allow": ["GET /api/search", "GET /api/dashboards/uid/*"],
        });
        sample.as_object().cloned().into_iter().collect()
    }

    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        check_keys(entry, &HTTP_KEYS, place)?;
        let written = entry.get("baseUrl").unwrap_or(&Value::Null);
        let base_url = validate_base_url(written, &format!("{place}: baseUrl"))?;
        let auth = check_auth(entry.get("auth"), place)?;
        let header_fields = check_header_fields(entry, place, false)?;
        same_header_name(&auth, &header_fields, place)?;
        let allow = check_allow(entry, place, true, false)?;
        check_rules(&allow, place)?;
        let block = check_http_block(entry, place, "GET /api/search", RequestOptions::default())?;
        let mut target = Object::new();
        target.insert("kind".into(), "http".into());
        if let Some(name) = entry.get("name") {
            target.insert("name".into(), name.clone());
        }
        target.insert("baseUrl".into(), base_url.into());
        target.insert("auth".into(), auth);
        target.extend(header_fields);
        target.insert("description".into(), description_of(entry));
        target.insert("allow".into(), allow_value(&allow));
        target.insert("block".into(), block.into());
        target.extend(check_review(entry, place, ctx.reviewers, &allow, false)?);
        Ok(target)
    }

    fn secrets(&self, target: &Object) -> Secrets {
        let mut secrets = auth_secrets(auth_of(target).as_ref());
        let own = std::mem::take(&mut secrets.env);
        let headers = entries_of(target, "secretHeaders")
            .into_iter()
            .map(|(_, variable)| variable);
        // Each variable once, as a set of JavaScript keeps them.
        for variable in own.iter().map(String::as_str).chain(headers) {
            if !secrets.env.iter().any(|name| name == variable) {
                secrets.env.push(variable.to_owned());
            }
        }
        secrets
    }

    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        let mut warnings = http_rule_warnings(target, RequestOptions::default());
        let address = shown(target, "baseUrl");
        warnings.extend(plain_http_warnings(&address, "baseUrl"));
        if let Some(Auth::Header { name, .. }) = auth_of(target) {
            warnings.extend(header_name_warnings(&name, "auth.headerName"));
        }
        warnings.extend(address_warnings(&address, "baseUrl", ADDRESS_WHY));
        warnings.extend(header_warnings(
            target.get("headers").and_then(Value::as_object),
            "headers",
        ));
        Some(warnings)
    }

    fn opening_message(&self, target: &Object, _extra_ca_bundle: Option<&str>) -> String {
        format!("{}, {}", address_of(target), auth_text(auth_of(target).as_ref()))
    }

    fn tunnel_way(&self) -> TunnelWay {
        TunnelWay::Streams
    }

    fn tunnel_to(&self, target: &Object, _secrets: &Env) -> Result<String, String> {
        Ok(url_address(&shown(target, "baseUrl")))
    }

    fn tunnel_checks_certificate(&self, target: &Object) -> bool {
        is_https(target)
    }

    fn value_problem(&self, target: &Object, secrets: &Env, _tunnelled: bool) -> Option<String> {
        let names = self.secrets(target).env;
        let values = pairs(&names, secrets);
        auth_problem(auth_of(target).as_ref(), &values)
            .or_else(|| secret_headers_problem(&entries_of(target, "secretHeaders"), &values))
    }

    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            let problem = self.value_problem(target, ctx.secrets, false);
            opened_or_failed(target, problem)
        })
    }

    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        let target = &opened.target;
        let mut record = Object::new();
        record.insert("kind".into(), "http".into());
        for key in ["name", "description", "allow"] {
            if let Some(value) = target.get(key) {
                record.insert(key.into(), value.clone());
            }
        }
        if let Some(block) = block_field(target) {
            record.insert("block".into(), block);
        }
        record.insert("baseUrl".into(), address_of(target).into());
        if let Some(auth) = target.get("auth") {
            record.insert("auth".into(), auth.clone());
        }
        for field in ["headers", "secretHeaders"] {
            if let Some(names) = keys_of(target, field) {
                record.insert(field.into(), names);
            }
        }
        record.insert("state".into(), "up".into());
        if ctx.reviewed {
            record.insert("review".into(), true.into());
        }
        record
    }

    fn down_message(&self, _session_target: &Object, _state: &str, _opened: &Opened) -> String {
        "the call service is not answering".to_owned()
    }

    fn back_message(&self) -> &'static str {
        "the call service is back"
    }

    fn decide(&self, target: &Object, input: &Value, _env: &Env) -> Decided {
        decide_call(target, input, RequestOptions::default(), &|_, _, _| None)
    }

    /// The check of ksproxy doctor: the host answers on its port, through the tunnel when the target has one.
    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        Box::pin(async move {
            let address = shown(&ctx.opened.target, "baseUrl");
            host_answers(&address, ctx.time_limit, ctx.stop, ctx.opened.tunnel.as_deref()).await
        })
    }

    /// `target` is the record, which has the names of the headers only: they and the address are those of the opened
    /// target.
    fn perform<'a>(
        &'a self,
        target: &'a Object,
        _decided: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        Box::pin(async move {
            let entry = &ctx.opened.target;
            let secret_headers = entries_of(entry, "secretHeaders");
            let names: Vec<String> = ctx.secrets.keys().cloned().collect();
            let values = pairs(&names, ctx.secrets);
            let mut headers = extra_headers(&entries_of(entry, "headers"), &secret_headers, &values);
            headers.extend(auth_header(auth_of(target).as_ref(), &values));
            send_call(ctx, RequestOptions::default(), &headers).await
        })
    }

    fn has_word_places(&self) -> bool {
        true
    }

    fn word_places(&self, input: &Value) -> Option<Places> {
        word_places(input)
    }

    fn brokered(&self) -> bool {
        true
    }

    fn hidden_forms(&self, target: &Object, secrets: &Env) -> Vec<String> {
        let names = self.secrets(target).env;
        let values = pairs(&names, secrets);
        let more: Vec<String> = if target.get("secretHeaders").is_some() {
            values.iter().flat_map(|(_, value)| trimmed_forms(value)).collect()
        } else {
            Vec::new()
        };
        encoded_forms(auth_of(target).as_ref(), &values, &more)
    }

    fn hidden_now(&self, opened: &Opened) -> Vec<String> {
        address_hidden(&shown(&opened.target, "baseUrl"))
    }

    fn check_input(&self, words: &[String]) -> Value {
        check_input(words)
    }

    fn cut_hint(&self) -> Option<&'static str> {
        Some(PAGING_HINT)
    }

    fn agent_section(&self, target: &Object) -> String {
        let name = shown(target, "name");
        let description = if target.get("description").is_some_and(js::is_truthy) {
            format!(" - {}", shown(target, "description"))
        } else {
            String::new()
        };
        let allow = allow_of(target);
        let mut lines = vec![
            format!("### http target `{name}`{description}"),
            String::new(),
            format!(
                "- Tool: `http_request` with `target: \"{name}\"`. The user fixed the host; give the method, the path from \"/\", and optionally a query object and a JSON body."
            ),
            format!("- Allowed requests: {}", describe_allow(&allow)),
        ];
        lines.extend(block_lines(target));
        if target.get("allow").and_then(Value::as_str) != Some("any") {
            lines.push(format!(
                "- A rule is a method and a path. `*` matches one path segment and `...` the rest of the path. {} The query is not checked against the rules.",
                endings_note(OVERRIDE_NAMES_NOTE)
            ));
        }
        lines.push(format!(
            "- You cannot set headers, and redirects are not followed. {QUERY_NOTE} The reply is the status, the content type and the body as text."
        ));
        if target.get("review").is_some_and(js::is_truthy) {
            lines.push(REVIEWED.to_owned());
        }
        lines.join("\n")
    }
}
