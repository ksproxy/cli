//! src/kinds/engines/http-service.js: the shape that two brokered kinds on the http engine share, elasticsearch and
//! rabbitmq. A kind gives its names, its notes and its fixed refusals; this gives the inventory checks for `url` and the
//! auth fields, the session, the decision and the request. The fixed refusals run before any rule.

use crate::block::{block_field, block_lines, check_http_block, http_rule_warnings};
use crate::http::{
    ADDRESS_WHY, PAGING_HINT, QUERY_NOTE, address_of, allow_of, allow_value, audited, auth_secrets, check_input,
    decide_call, definition_of, description_of, detail_text, endings_note, is_https, opened_or_failed, pairs,
    send_call, shown, word_places,
};
use ksp_base::allowlist::{Allow, Refusal, describe_allow, is_regex_rule};
use ksp_base::checks::{
    Checked as Valid, InventoryError, address_hidden, address_warnings, check_allow, check_keys, check_review,
    check_secret_variable, plain_http_warnings,
};
use ksp_base::doctor::{Checked, DOCTOR_MAX_BYTES, hidden_of, http_verdict};
use ksp_base::http::auth::{Auth, auth_header, auth_problem, encoded_forms};
use ksp_base::http::matching::{Checked as Refused, not_named};
use ksp_base::http::request::{Request, RequestOptions, read_request};
use ksp_base::http::rule::{Split, ending_problem, rule_problem, split_rule};
use ksp_base::http::send::{Call, Sent, send, url_address, validate_base_url};
use ksp_base::shared::REVIEWED;
use ksp_base::spans::Places;
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Checkup, Decided, Kind, Names, OpenCtx, OpenFailed, Opened, Performed, RecordCtx,
    Secrets, Tool, TunnelWay, ValidateCtx,
};
use ksp_base::{Env, Object, js};
use serde_json::{Value, json};

/// A fixed refusal of a kind: what is refused and the short text; the words of the request that it tests (indexes into
/// `request_words`: 0 the method, i + 1 the segment i), and the body key or the query name that it tests; `closed` when
/// no rule can pass it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixedItem {
    pub what: String,
    pub short: String,
    pub words: Vec<usize>,
    pub key: Option<String>,
    pub query: Option<String>,
    pub closed: bool,
}

impl FixedItem {
    pub fn new(what: impl Into<String>, short: impl Into<String>, words: &[usize]) -> FixedItem {
        FixedItem {
            what: what.into(),
            short: short.into(),
            words: words.to_vec(),
            key: None,
            query: None,
            closed: false,
        }
    }
}

/// Whether a rule passes a fixed refusal: it is not closed, it tests something, and the rule names every word it tests,
/// the body key by +key: and the query name by +query:, each with the exact name.
fn passes(item: &FixedItem, named: &[bool], endings: Option<&Split>) -> bool {
    let tested = item.words.len() + usize::from(item.key.is_some()) + usize::from(item.query.is_some());
    let in_list = |name: &Option<String>, list: Option<&Vec<String>>| {
        name.as_ref()
            .is_none_or(|name| list.is_some_and(|list| list.contains(name)))
    };
    !item.closed
        && tested > 0
        && item.words.iter().all(|&i| named.get(i) == Some(&true))
        && in_list(&item.key, endings.map(|e| &e.keys))
        && in_list(&item.query, endings.map(|e| &e.queries))
}

/// The first fixed refusal of the list that the rule does not pass, or None; one that a rule can pass says what it
/// refuses, for `decide_request`. `word` is the kind's word for the reason.
pub fn first_refusal(items: &[FixedItem], word: &str, named: &[bool], endings: Option<&Split>) -> Option<Refused> {
    let item = items.iter().find(|item| !passes(item, named, endings))?;
    if item.closed {
        return Some(Refused {
            refusal: Refusal::new(
                format!(
                    "{} is refused for every {word} target, whatever the rules say.",
                    item.what
                ),
                item.short.clone(),
            ),
            what: None,
        });
    }
    Some(not_named(
        format!("{} is not allowed here", item.what),
        item.short.clone(),
    ))
}

/// A path segment as a fixed refusal compares it: percent-encodings decoded, one byte a character, and lower case.
pub(crate) fn plain_segment(segment: &str) -> String {
    let mut out = String::new();
    let mut rest = segment;
    while let Some(at) = rest.find('%') {
        let (before, after) = rest.split_at(at);
        out.push_str(before);
        let hex = after
            .get(1..3)
            .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(byte) => {
                out.push(char::from(byte));
                rest = after.get(3..).unwrap_or_default();
            }
            None => {
                out.push('%');
                rest = after.get(1..).unwrap_or_default();
            }
        }
    }
    out.push_str(rest);
    js::lower(&out)
}

/// What a +key: or +query: ending of a rule may name on a kind, and the words of the rule errors.
pub(crate) struct Endings {
    pub key: fn(&str) -> bool,
    pub keys_text: &'static str,
    pub query_names: &'static [&'static str],
    pub form_text: &'static str,
}

/// What a kind gives (`spec` of the JavaScript).
pub(crate) struct Spec {
    pub names: Names,
    pub tool: Tool,
    pub api_key: bool,
    pub sample: fn() -> Value,
    pub example: &'static str,
    pub description: &'static str,
    pub bullet: &'static str,
    pub title: &'static str,
    pub refused_note: fn() -> String,
    pub endings: Endings,
    pub endings_note: &'static str,
    pub vhost_note: Option<&'static str>,
    pub fixed: fn(&Request, &[bool], Option<&Split>) -> Option<Refused>,
    /// The fixed GET of the doctor check, and the detail of its JSON answer, or None.
    pub doctor_path: &'static str,
    pub doctor_describe: fn(&Value) -> Option<String>,
}

/// A kind built on the shared shape.
#[derive(Clone, Copy)]
pub struct Service(pub(crate) &'static Spec);

/// The auth of an entry: basic from `userEnv` and `passwordEnv`, an API key from `apiKeyEnv`, or null. Both forms is an
/// error.
fn read_auth(entry: &Object, place: &str) -> Valid<Value> {
    let user = entry.get("userEnv");
    let password = entry.get("passwordEnv");
    let api_key = entry.get("apiKeyEnv");
    let fail = |text: String| Err(InventoryError(text));
    if api_key.is_some() && (user.is_some() || password.is_some()) {
        return fail(format!("{place}: give userEnv and passwordEnv, or apiKeyEnv, not both"));
    }
    if user.is_some() != password.is_some() {
        return fail(format!("{place}: userEnv and passwordEnv must be given together"));
    }
    if let Some(api_key) = api_key {
        let name = check_secret_variable(api_key, &format!("{place}: apiKeyEnv"), "the API key")?;
        return Ok(json!({ "apiKeyEnv": name }));
    }
    let (Some(user), Some(password)) = (user, password) else {
        return Ok(Value::Null);
    };
    let user = check_secret_variable(user, &format!("{place}: userEnv"), "the user name")?;
    let password = check_secret_variable(password, &format!("{place}: passwordEnv"), "the password")?;
    Ok(json!({ "basicUserEnv": user, "basicPasswordEnv": password }))
}

/// The variable of an API key target.
fn api_key_env(target: &Object) -> Option<String> {
    let name = target.get("auth")?.get("apiKeyEnv")?;
    Some(js::to_text(name))
}

/// The auth as the engine's helpers know it: an API key is a header form with one value that must be printable ASCII.
fn engine_auth(target: &Object) -> Option<Auth> {
    match api_key_env(target) {
        Some(value_env) => Some(Auth::Header {
            name: "x-api-key".to_owned(),
            value_env,
        }),
        None => target.get("auth").and_then(Auth::of),
    }
}

fn auth_text(target: &Object) -> String {
    if let Some(name) = api_key_env(target) {
        return format!("API key from {name}");
    }
    match target.get("auth").and_then(Auth::of) {
        Some(Auth::Basic { user_env, password_env }) => format!("basic auth from {user_env} and {password_env}"),
        _ => "no auth".to_owned(),
    }
}

/// The one header of the auth: `ApiKey` for an API key, else the header of the engine.
fn headers_of(target: &Object, secrets: &[(&str, &str)]) -> Vec<(String, String)> {
    match api_key_env(target) {
        Some(name) => {
            let key = secrets.iter().find(|(n, _)| *n == name).map_or("", |(_, v)| v);
            vec![("authorization".to_owned(), format!("ApiKey {key}"))]
        }
        None => auth_header(engine_auth(target).as_ref(), secrets),
    }
}

/// A list written with commas, each item in backticks.
pub(crate) fn code(items: &[&str]) -> String {
    let quoted: Vec<String> = items.iter().map(|item| format!("`{item}`")).collect();
    quoted.join(", ")
}

impl Service {
    fn options(&self) -> RequestOptions {
        RequestOptions {
            vhost_segment: self.0.vhost_note.is_some(),
        }
    }

    /// A word rule is a request line: METHOD /path and its endings, and each +key: and +query: ending names a thing that
    /// the kind refuses.
    fn check_rules(&self, allow: &Allow, place: &str) -> Valid<()> {
        let Allow::Rules(rules) = allow else {
            return Ok(());
        };
        let endings = &self.0.endings;
        let form = format!(
            "a rule is a method and a path, for example {}, and may end in +body to allow a JSON body{}",
            self.0.example, endings.form_text
        );
        for (i, rule) in rules.iter().enumerate() {
            if is_regex_rule(rule) {
                continue;
            }
            let options = self.options();
            let problem = rule_problem(rule, &form, options).or_else(|| {
                let split = split_rule(rule, options)?;
                ending_problem(&split, &endings.key, endings.keys_text, endings.query_names)
            });
            if let Some(problem) = problem {
                return Err(InventoryError(format!("{place}: allow[{i}]: {problem}")));
            }
        }
        Ok(())
    }
}

impl Kind for Service {
    fn names(&self) -> &'static Names {
        &self.0.names
    }

    fn tool(&self) -> &'static Tool {
        &self.0.tool
    }

    fn definition(&self) -> Value {
        definition_of(self.0.tool.name, self.0.description)
    }

    fn tool_bullet(&self) -> &'static str {
        self.0.bullet
    }

    fn audited_detail(&self, call: &Value) -> Option<Value> {
        Some(audited(call))
    }

    fn detail_text(&self, recorded: &Object) -> Option<String> {
        Some(detail_text(recorded))
    }

    fn sample(&self) -> Vec<Object> {
        (self.0.sample)().as_object().cloned().into_iter().collect()
    }

    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Valid<Object> {
        let api_key = ["apiKeyEnv"].into_iter().filter(|_| self.0.api_key);
        let keys: Vec<&str> = ["name", "url", "userEnv", "passwordEnv"]
            .into_iter()
            .chain(api_key)
            .chain(["description", "allow", "block", "review"])
            .collect();
        check_keys(entry, &keys, place)?;
        let written = entry.get("url").unwrap_or(&Value::Null);
        let base_url = validate_base_url(written, &format!("{place}: url"))?;
        let auth = read_auth(entry, place)?;
        let allow = check_allow(entry, place, true, false)?;
        self.check_rules(&allow, place)?;
        let block = check_http_block(entry, place, self.0.example, self.options())?;
        let mut target = Object::new();
        target.insert("kind".into(), self.0.names.key.into());
        if let Some(name) = entry.get("name") {
            target.insert("name".into(), name.clone());
        }
        target.insert("baseUrl".into(), base_url.into());
        target.insert("auth".into(), auth);
        target.insert("description".into(), description_of(entry));
        target.insert("allow".into(), allow_value(&allow));
        target.insert("block".into(), block.into());
        target.extend(check_review(entry, place, ctx.reviewers, &allow, false)?);
        Ok(target)
    }

    fn secrets(&self, target: &Object) -> Secrets {
        auth_secrets(engine_auth(target).as_ref())
    }

    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        let mut warnings = http_rule_warnings(target, self.options());
        let address = shown(target, "baseUrl");
        warnings.extend(plain_http_warnings(&address, "url"));
        warnings.extend(address_warnings(&address, "url", ADDRESS_WHY));
        Some(warnings)
    }

    fn opening_message(&self, target: &Object, _extra_ca_bundle: Option<&str>) -> String {
        format!("{}, {}", address_of(target), auth_text(target))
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
        auth_problem(engine_auth(target).as_ref(), &pairs(&names, secrets))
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
        record.insert("kind".into(), self.0.names.key.into());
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
        decide_call(target, input, self.options(), &self.0.fixed)
    }

    fn perform<'a>(
        &'a self,
        target: &'a Object,
        _decided: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        Box::pin(async move {
            let names: Vec<String> = ctx.secrets.keys().cloned().collect();
            let headers = headers_of(target, &pairs(&names, ctx.secrets));
            send_call(ctx, self.options(), &headers).await
        })
    }

    /// The one fixed GET of the kind through the same `send`, never a rule of the agent.
    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        Box::pin(async move {
            let target = &ctx.opened.target;
            let spec = self.0;
            let request = format!("GET {}", spec.doctor_path);
            let input = json!({ "method": "GET", "path": spec.doctor_path });
            let names = self.secrets(target).env;
            let values = pairs(&names, ctx.secrets);
            let headers = headers_of(target, &values);
            let address = shown(target, "baseUrl");
            let by_owner = ctx.stop.clone();
            let (time_limit, stop, tunnel) = (ctx.time_limit, ctx.stop, ctx.opened.tunnel.as_deref());
            // The paths of the kinds are fixed, so the reader takes them.
            let sent = async {
                let request = read_request(&input, self.options()).ok()?;
                let call = Call {
                    base_url: &address,
                    headers: &headers,
                    request: &request,
                    timeout: time_limit,
                    max_bytes: DOCTOR_MAX_BYTES,
                    stop: Some(stop),
                    tunnel,
                };
                send(call).await.ok()
            };
            let sent: Sent = sent.await.unwrap_or_default();
            let mut forms = encoded_forms(engine_auth(target).as_ref(), &values, &[]);
            forms.extend(address_hidden(&address));
            let hidden = hidden_of(values.iter().map(|(_, value)| *value), &forms);
            let result = Checked {
                exit_code: sent.performed.exit_code,
                stdout: &sent.performed.stdout,
                stderr: &sent.performed.stderr,
                timed_out: sent.performed.timed_out,
                reason: sent.reason,
            };
            let verdict = http_verdict(&result, &request, &spec.doctor_describe, &hidden, *by_owner.borrow());
            Checkup {
                ok: verdict.ok,
                detail: verdict.detail,
                way_out: None,
            }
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
        encoded_forms(engine_auth(target).as_ref(), &pairs(&names, secrets), &[])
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
        let spec = &self.0;
        let name = shown(target, "name");
        let description = if target.get("description").is_some_and(js::is_truthy) {
            format!(" - {}", shown(target, "description"))
        } else {
            String::new()
        };
        let mut lines = vec![
            format!("### {} `{name}`{description}", spec.title),
            String::new(),
            format!(
                "- Tool: `{}` with `target: \"{name}\"`. The user fixed the host; give the method, the path from \"/\", and optionally a query object and a JSON body.",
                spec.tool.name
            ),
            format!("- Allowed requests: {}", describe_allow(&allow_of(target))),
        ];
        lines.extend(block_lines(target));
        if target.get("allow").and_then(Value::as_str) != Some("any") {
            let (method, path) = spec.example.split_once(' ').unwrap_or((spec.example, "/"));
            let segments = path.get(1..).unwrap_or_default().split('/').map(|s| format!("/{s}"));
            let split: Vec<String> = std::iter::once(method.to_owned())
                .chain(segments)
                .map(|word| format!("`{word}`"))
                .collect();
            lines.push(format!(
                "- A rule is the method, then one word per path segment: `{}` is {}. `*` matches one path segment and `...` the rest of the path. {} The query is not checked against the rules.",
                spec.example,
                split.join(", "),
                endings_note(spec.endings_note)
            ));
        }
        if let Some(note) = spec.vhost_note {
            lines.push(format!("- {note}"));
        }
        lines.push(format!(
            "- {} These are refused unless a rule names each word that they test, and a reviewer cannot allow them.",
            (spec.refused_note)()
        ));
        lines.push(format!(
            "- You cannot set headers, and redirects are not followed. {QUERY_NOTE} The reply is the status, the content type and the body as text."
        ));
        if target.get("review").is_some_and(js::is_truthy) {
            lines.push(REVIEWED.to_owned());
        }
        lines.join("\n")
    }
}
