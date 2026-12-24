//! src/rule-tester.js: the rule test of the page of `ksproxy start --view`, on the side of `start`. The page asks over
//! its standard output, one line per question, and `start` answers on the page's standard input. It takes exactly one
//! type of line, `{test: {id, mode, project, kind, name, input, logged}}`; any other is dropped and counted, never acted
//! on. The answer is built field by field, with no field of a connection, no value of the environment and no error text
//! of a kind. A test never writes an audit entry, never runs a program, never asks the reviewer, never changes a rule.

use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Instant;

use ksp_agent::tools::{ReviewRoute, review_route};
use ksp_base::allowlist::{Decision, is_regex_rule, marked, rule_sample};
use ksp_base::mcp_names::describe_rule;
use ksp_base::own::own_name_of_tool;
use ksp_base::rules_id::{REVIEW_AT, is_rules_id, rule_at_of, rule_at_place, target_rules_id};
use ksp_base::text::{clip, sanitize_for_terminal};
use ksp_base::traits::{Decided, Detail, Kind, Kinds};
use ksp_base::{Env, Object, js, spans};
use ksp_sql::engines::sql::{Dialect, rule_statement, split_rule};
use ksp_web::rules_history::{rule_text_at, rules_at};
use serde_json::{Value, json};

// The codes of a failed test, each with its fixed text.
const TEST_ERRORS: [(&str, &str); 7] = [
    ("bad_request", "the test is not valid"),
    ("too_large", "the test is too large"),
    ("busy", "a test is running; try again in a moment"),
    ("timeout", "the test took too long"),
    ("unknown_target", "no such target in this start"),
    ("closed", "the target is not open"),
    ("unsupported", "this test is not available for this target"),
];
// The most tests that start takes in one second; more are answered busy.
const RATE_PER_SECOND: usize = 5;
// The most characters of an input to try.
const MAX_INPUT: usize = 1000;
// The most examples of each verdict, and the most decisions made for one list.
const MAX_EXAMPLES: usize = 3;
const MAX_CANDIDATES: usize = 12;
// The time that the examples of one target may take, in ms: no decision starts after it. A decision can take as long as
// a slow regex rule may, so the examples stop early rather than late.
const EXAMPLES_BUDGET_MS: u64 = 1000;
const TO_REVIEWER: &str = "goes to the reviewer";
const HIDDEN_REASON: &str = "refused: the reason names a setting of this target, so it is not shown here";
const FAILED_REASON: &str = "the check could not be made";
const REASON_MAX: usize = 500;
const RULE_MAX: usize = 2000;
const NAME_MAX: usize = 200;
// The largest whole number that a number of JavaScript holds exactly.
const MAX_SAFE: f64 = 9_007_199_254_740_991.0;
const MESSAGE_KEYS: [&str; 7] = ["id", "mode", "project", "kind", "name", "input", "logged"];
const LOGGED_KEYS: [&str; 3] = ["decision", "ruleAt", "rulesVersion"];
// The clips of `clip_entry` of the log and of the request of an http entry: a text that long and ending in "…" may have
// been cut.
const COMMAND_CLIP: usize = 2000;
const ARG_CLIP: usize = 500;
const MAX_ARGS: usize = 50;
const METHOD_CLIP: usize = 20;
const PATH_CLIP: usize = 512;
// The variables of start whose values are never shown.
const HIDDEN_VARIABLES: [&str; 4] = ["HOME", "KSPROXY_CONFIG_DIR", "KSPROXY_STATE_DIR", "XDG_CONFIG_HOME"];
// The fields of a target that a test may show: its rules and what the page shows anyway.
const SHOWN_FIELDS: [&str; 7] = ["kind", "name", "description", "allow", "block", "review", "state"];

fn failure(code: &str) -> Value {
    let text = TEST_ERRORS.iter().find(|(known, _)| *known == code);
    let mut answer = json!({"ok": false, "code": code});
    if let Some((_, text)) = text {
        answer["error"] = (*text).into();
    }
    answer
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Try,
    Line,
    Examples,
}

/// What a line of the log says of its call.
struct Logged {
    decision: String,
    rule_at: Option<String>,
    rules_version: Option<String>,
}

/// One test that the page asks for.
struct Request {
    id: Value,
    mode: Mode,
    project: String,
    kind: String,
    name: String,
    input: Value,
    logged: Option<Logged>,
}

impl Request {
    // The message as it was read.
    #[cfg(test)]
    fn to_value(&self) -> Value {
        let mode = match self.mode {
            Mode::Try => "try",
            Mode::Line => "line",
            Mode::Examples => "examples",
        };
        let logged = self.logged.as_ref().map(
            |logged| json!({"decision": logged.decision, "ruleAt": logged.rule_at, "rulesVersion": logged.rules_version}),
        );
        json!({"id": self.id, "mode": mode, "project": self.project, "kind": self.kind, "name": self.name,
            "input": self.input, "logged": logged})
    }
}

fn has_keys<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Object> {
    let object = value.as_object()?;
    (object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key))).then_some(object)
}

// A text of at most 64, or null.
fn short_or_null(value: &Value) -> Option<Option<String>> {
    match value {
        Value::Null => Some(None),
        Value::String(text) if js::len(text) <= 64 => Some(Some(text.clone())),
        _ => None,
    }
}

fn read_logged(value: &Value) -> Option<Logged> {
    let object = has_keys(value, &LOGGED_KEYS)?;
    let decision = object.get("decision")?.as_str()?;
    if decision != "allowed" && decision != "refused" {
        return None;
    }
    Some(Logged {
        decision: decision.into(),
        rule_at: short_or_null(object.get("ruleAt")?)?,
        rules_version: short_or_null(object.get("rulesVersion")?)?,
    })
}

// The test of one line from the page, or None for anything else: exactly {test: {...}} with the seven fields, each of its
// type: id a whole number from 0, mode one of the three, project and name short texts, kind the key of a kind of ksproxy,
// those of `kinds`, or what has the shape of the name of an own kind (the project is not known yet; `answer_test` says
// whether it has such a kind), input
// null for examples and not null to try, logged the logged part for line and null else.
fn read_test_message(kinds: &Kinds, line: &Value) -> Option<Request> {
    let test = has_keys(line, &["test"])?.get("test")?;
    let test = has_keys(test, &MESSAGE_KEYS)?;
    let id = test.get("id")?;
    let number = id.as_f64()?;
    if number.fract() != 0.0 || !(0.0..=MAX_SAFE).contains(&number) {
        return None;
    }
    let mode = match test.get("mode")?.as_str()? {
        "try" => Mode::Try,
        "line" => Mode::Line,
        "examples" => Mode::Examples,
        _ => return None,
    };
    let name_of = |key: &str| {
        let text = test.get(key)?.as_str()?;
        (!text.is_empty() && js::len(text) <= NAME_MAX).then(|| text.to_owned())
    };
    let kind = test.get("kind")?.as_str()?;
    let input = test.get("input")?;
    let logged = test.get("logged")?;
    let fits = match mode {
        Mode::Examples => input.is_null(),
        Mode::Try => !input.is_null(),
        Mode::Line => true,
    };
    let logged = match mode {
        Mode::Line => Some(read_logged(logged)?),
        _ if logged.is_null() => None,
        _ => return None,
    };
    let named = kinds.by_key(kind).is_some() || own_name_of_tool(kinds, &format!("{kind}_exec")).is_some();
    (fits && named).then_some(())?;
    Some(Request {
        id: id.clone(),
        mode,
        project: name_of("project")?,
        kind: kind.into(),
        name: name_of("name")?,
        input: input.clone(),
        logged,
    })
}

// The by of a ruleAt: allow, block, check, review, or the bare form; None for none.
fn by_of(rule_at: Option<&str>) -> Option<&'static str> {
    let rule_at = rule_at?;
    if rule_at == REVIEW_AT {
        return Some("review");
    }
    if rule_at.starts_with("check") {
        return Some("check");
    }
    if let Some((list, _)) = rule_at_place(rule_at) {
        return Some(list);
    }
    ["any", "programs", "none", "reader"]
        .into_iter()
        .find(|bare| *bare == rule_at)
}

// A rule of a list as one line: a text as it is, an MCP rule as `describe_rule` writes it; None for any other.
fn shown_rule(rule: &Value) -> Option<String> {
    if let Value::String(text) = rule {
        return Some(text.clone());
    }
    let named = rule.as_object()?.get("arguments").filter(|named| !named.is_null())?;
    let some = match named {
        Value::Object(object) => !object.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::String(text) => !text.is_empty(),
        _ => false,
    };
    (some || rule.get("tool").is_some_and(Value::is_string)).then(|| describe_rule(rule))
}

// The text of the rule that `rule_at` names in the target's own lists, cut at `RULE_MAX`.
fn rule_text_of(target: &Object, rule_at: &str) -> Option<String> {
    let (list, index) = rule_at_place(rule_at)?;
    let rule = target.get(list)?.as_array()?.get(usize::try_from(index).ok()?)?;
    shown_rule(rule).map(|text| clip(&text, RULE_MAX))
}

// Every value of a target that is not shown: each text and number of every field but `SHOWN_FIELDS`, at every depth (the
// pieces of a text between ":" too, such as the folders of a PATH), and the folders of start's environment. Only those
// of 3 characters and more.
fn hidden_values(target: &Object, env: &Env) -> Vec<String> {
    struct Found {
        seen: HashSet<String>,
        list: Vec<String>,
    }
    impl Found {
        fn add(&mut self, value: &str) {
            for piece in std::iter::once(value).chain(value.split(':')) {
                if js::len(piece) >= 3 && self.seen.insert(piece.to_owned()) {
                    self.list.push(piece.to_owned());
                }
            }
        }
        fn walk(&mut self, value: &Value) {
            match value {
                Value::Array(items) => items.iter().for_each(|item| self.walk(item)),
                Value::Object(object) => object.values().for_each(|item| self.walk(item)),
                Value::String(text) => self.add(text),
                Value::Number(_) => self.add(&js::to_text(value)),
                _ => {}
            }
        }
    }
    let mut found = Found {
        seen: HashSet::new(),
        list: Vec::new(),
    };
    let fields = target.iter().filter(|(key, _)| !SHOWN_FIELDS.contains(&key.as_str()));
    fields.for_each(|(_, value)| found.walk(value));
    HIDDEN_VARIABLES
        .iter()
        .filter_map(|name| env.get(*name))
        .for_each(|value| found.add(value));
    found.list
}

// The reason of a refusal as the page gets it: control and invisible characters written out, cut at `REASON_MAX`; the
// fixed `HIDDEN_REASON` when it holds a value of `hidden_values`.
fn clean_reason(text: &str, target: &Object, env: &Env) -> String {
    let cleaned = clip(&sanitize_for_terminal(text), REASON_MAX);
    let held = hidden_values(target, env)
        .iter()
        .any(|value| text.contains(value) || cleaned.contains(value));
    if held { HIDDEN_REASON.into() } else { cleaned }
}

// The size of an input in characters: a text's length, the words of a list joined by spaces, an object as JSON.
fn input_size(input: &Value) -> usize {
    match input {
        Value::String(text) => js::len(text),
        Value::Array(items) => {
            let word = |item: &Value| match item {
                Value::Null => 0,
                _ => js::len(&js::to_text(item)),
            };
            items.iter().map(word).sum::<usize>() + items.len().saturating_sub(1)
        }
        _ => js::len(&js::stringify(input)),
    }
}

// Whether an input has the type that the tool of the kind takes.
fn input_typed(kind: &dyn Kind, input: &Value) -> bool {
    match kind.tool().detail {
        Detail::Object => input.is_object(),
        Detail::Words => input
            .as_array()
            .is_some_and(|words| !words.is_empty() && words.iter().all(Value::is_string)),
        Detail::Text => input.is_string(),
    }
}

/// The decision of the kind on the input, made while marking.
struct Fresh {
    decided: Decided,
    rule_at: Option<String>,
}

// None when `decide` fails.
fn decide_now(kind: &dyn Kind, target: &Object, input: &Value, env: &Env) -> Option<Fresh> {
    let decide = || marked(|| kind.decide(target, input, env));
    let decided = catch_unwind(AssertUnwindSafe(decide)).ok()?;
    let allow = target.get("allow").unwrap_or(&Value::Null);
    let rule_at = rule_at_of(&decided.to_json(), allow);
    Some(Fresh { decided, rule_at })
}

// The verdict of a decision as a call would have it before the reviewer: allowed, reviewer (the refusal goes to the
// reviewer of a target with review on), or refused with the note of `review_route`, when it gives one.
fn verdict_of(kind: &dyn Kind, target: &Object, decided: &Decided) -> (&'static str, Option<String>) {
    let Decision::Refused(refused) = &decided.ruled else {
        return ("allowed", None);
    };
    let review = target.get("review") == Some(&Value::Bool(true));
    let route = review_route(
        kind,
        false,
        refused.unmatched,
        decided.not_reviewed.as_deref(),
        decided.argv.as_deref(),
        review,
    );
    match route {
        Some(ReviewRoute::Argv(_)) => ("reviewer", None),
        Some(ReviewRoute::Note(note)) => ("refused", Some(note)),
        None => ("refused", None),
    }
}

// The logged text of an input and the marks of the decision in it: None for a kind without word places, or whose places
// cannot be found.
fn places_of(kind: &dyn Kind, input: &Value, decided: &Decided) -> Option<(String, Value)> {
    if !kind.has_word_places() {
        return None;
    }
    let find = || {
        catch_unwind(AssertUnwindSafe(|| kind.word_places(input)))
            .ok()
            .flatten()
    };
    let places = find()?;
    let text = places.text.clone();
    let marks = spans::spans_of(move || Some(places), decided.ruled.trace());
    Some((text, marks.iter().map(spans::Span::to_json).collect()))
}

// The reason of a refusal, with the note of `review_route` when it gives one, cleaned.
fn refusal_reason(decided: &Decided, note: Option<&str>, target: &Object, env: &Env) -> Option<String> {
    let Decision::Refused(refused) = &decided.ruled else {
        return None;
    };
    let reason = match note {
        Some(note) => format!("{}. {note}", refused.reason),
        None => refused.reason.clone(),
    };
    Some(clean_reason(&reason, target, env))
}

/// An answer, field by field.
#[derive(Default)]
struct Answer {
    verdict: String,
    rule_at: Option<String>,
    rule: Option<String>,
    reason: Option<String>,
    marks: Option<Value>,
    why: Option<&'static str>,
    text: Option<String>,
    ts: Option<String>,
}

impl Answer {
    fn value(self) -> Value {
        let by = by_of(self.rule_at.as_deref());
        json!({"ok": true, "verdict": self.verdict, "ruleAt": self.rule_at, "rule": self.rule, "by": by,
            "reason": self.reason, "marks": self.marks, "why": self.why, "text": self.text, "ts": self.ts})
    }
}

// One decision as the answer of try.
fn decided_answer(kind: &dyn Kind, target: &Object, input: &Value, env: &Env) -> Value {
    let Some(fresh) = decide_now(kind, target, input, env) else {
        return Answer {
            verdict: "refused".into(),
            reason: Some(FAILED_REASON.into()),
            ..Answer::default()
        }
        .value();
    };
    // Node's `decide` fails on a list it cannot walk; a kind of Rust refuses with the words of the list instead.
    let unread = ksp_base::allowlist::Allow::read(target.get("allow").unwrap_or(&Value::Null)).err();
    if let Decision::Refused(refused) = &fresh.decided.ruled
        && unread.as_ref() == Some(&refused.reason)
    {
        return Answer {
            verdict: "refused".into(),
            reason: Some(FAILED_REASON.into()),
            ..Answer::default()
        }
        .value();
    }
    let (verdict, note) = verdict_of(kind, target, &fresh.decided);
    let reason = match verdict {
        "reviewer" => Some(TO_REVIEWER.into()),
        "refused" => refusal_reason(&fresh.decided, note.as_deref(), target, env),
        _ => None,
    };
    let places = places_of(kind, input, &fresh.decided);
    let why = places.is_none().then_some("kind");
    let (text, marks) = places.unzip();
    Answer {
        verdict: verdict.into(),
        rule: fresh.rule_at.as_deref().and_then(|at| rule_text_of(target, at)),
        rule_at: fresh.rule_at,
        reason,
        marks,
        why,
        text,
        ts: None,
    }
    .value()
}

// The input of a line exactly as the call had it, or None when the log may keep only part of it: a command of 2000
// characters that ends in "…", 50 arguments or an argument of 500 that ends in "…", a request with a query or a body, or
// a method or path at its clip; and an input of the wrong type.
fn exact_input(kind: &dyn Kind, input: &Value) -> Option<Value> {
    let cut = |text: &str, max: usize| js::len(text) == max && text.ends_with('…');
    if !input_typed(kind, input) {
        return None;
    }
    match kind.tool().detail {
        Detail::Object => {
            let method = input.get("method")?.as_str()?;
            let path = input.get("path")?.as_str()?;
            if input.get("query").is_some() || input.get("body") == Some(&Value::Bool(true)) {
                return None;
            }
            let whole = !cut(method, METHOD_CLIP) && !cut(path, PATH_CLIP);
            whole.then(|| json!({"method": method, "path": path}))
        }
        Detail::Words => {
            let words = input.as_array()?;
            let cut_one = |word: &Value| word.as_str().is_some_and(|word| cut(word, ARG_CLIP));
            (words.len() < MAX_ARGS && !words.iter().any(cut_one)).then(|| input.clone())
        }
        Detail::Text => {
            let command = kind.tool().detail_key == "command";
            let cut_command = input.as_str().is_some_and(|text| cut(text, COMMAND_CLIP));
            (!command || !cut_command).then(|| input.clone())
        }
    }
}

// Whether a decision made now agrees with the line: the same rule (ruleAt) and the same outcome. A line that the reviewer
// allowed (ruleAt review) agrees with a refusal that goes to the reviewer; one that the reviewer refused has the ruleAt
// of the first decision.
fn agrees(logged: &Logged, verdict: &str, rule_at: Option<&str>) -> bool {
    if logged.rule_at.as_deref() == Some(REVIEW_AT) {
        return verdict == "reviewer" && logged.decision == "allowed";
    }
    rule_at == logged.rule_at.as_deref() && (verdict == "allowed") == (logged.decision == "allowed")
}

// The answer for a line of the log: the verdict and rule of the line, its rule text and ts from the rules history, and
// the marks only when deciding again now agrees with the line; else why. An old line (no rulesVersion) is never decided
// again.
fn line_answer(
    kind: &dyn Kind,
    request: &Request,
    logged: &Logged,
    env: &Env,
    kinds: &Kinds,
    target_of: &TargetOf,
) -> Value {
    let mut known = Answer {
        verdict: logged.decision.clone(),
        rule_at: logged.rule_at.clone(),
        ..Answer::default()
    };
    let why = |mut known: Answer, why: &'static str| {
        known.why = Some(why);
        known.value()
    };
    let Some(v) = logged.rules_version.as_deref().filter(|v| is_rules_id(v)) else {
        return why(known, "old");
    };
    let key = kind.names().key;
    let text = logged
        .rule_at
        .as_deref()
        .and_then(|at| rule_text_at(kinds, env, key, &request.name, v, at));
    known.rule = text.map(|text| clip(&text, RULE_MAX));
    known.ts = rules_at(kinds, env, key, &request.name, v).map(|set| set.ts);
    if !kind.has_word_places() {
        return why(known, "kind");
    }
    let Some(Tested::Open(target)) = target_of(key, &request.name) else {
        return why(known, "closed");
    };
    let Some(exact) = exact_input(kind, &request.input) else {
        return why(known, "clipped");
    };
    let same = target_rules_id(key, &target).as_deref() == Some(v);
    let Some(fresh) = same.then(|| decide_now(kind, &target, &exact, env)).flatten() else {
        return why(known, "differs");
    };
    let (verdict, note) = verdict_of(kind, &target, &fresh.decided);
    if !agrees(logged, verdict, fresh.rule_at.as_deref()) {
        return why(known, "differs");
    }
    let places = places_of(kind, &exact, &fresh.decided);
    if verdict == "refused" {
        known.reason = refusal_reason(&fresh.decided, note.as_deref(), &target, env);
    }
    known.why = places.is_none().then_some("kind");
    (known.text, known.marks) = places.unzip();
    known.value()
}

// The simplest request of an http rule METHOD /path [+body ...]: a method * as GET, a segment * as x, \* as *, ... left
// out; a body {} with +body. None for a regex rule or another form.
fn request_sample(rule: &Value) -> Option<Value> {
    let rule = rule.as_str().filter(|rule| !is_regex_rule(rule))?;
    let mut words = js::split_space(js::trim(rule)).into_iter();
    let method = words.next()?;
    let path = words.next()?.strip_prefix('/')?;
    let segment = |one: &str| match one {
        "*" => "x".to_owned(),
        "\\*" => "*".to_owned(),
        _ => one.to_owned(),
    };
    let segments: Vec<String> = path.split('/').filter(|one| *one != "...").map(segment).collect();
    let method = if method == "*" { "GET" } else { method };
    let mut request = json!({"method": method, "path": format!("/{}", segments.join("/"))});
    if words.any(|ending| ending == "+body") {
        request["body"] = json!({});
    }
    Some(request)
}

/// The examples of a kind that has them.
#[derive(Clone, Copy)]
enum Sampler {
    Command,
    Kubernetes,
    Http,
    Sql(Dialect),
}

// By the base key: an own kind has the sampler of the command kind.
fn sampler_of(key: &str) -> Option<Sampler> {
    Some(match key {
        "ssh" | "local" | "command" => Sampler::Command,
        "kubernetes" => Sampler::Kubernetes,
        "http" => Sampler::Http,
        "postgres" => Sampler::Sql(Dialect::Postgres),
        "mysql" => Sampler::Sql(Dialect::Mysql),
        "sqlite" => Sampler::Sql(Dialect::Sqlite),
        "oracle" => Sampler::Sql(Dialect::Oracle),
        "cassandra" => Sampler::Sql(Dialect::Cql),
        "mssql" => Sampler::Sql(Dialect::Tsql),
        _ => return None,
    })
}

// The simplest input of a word rule as words, or None (a regex rule, a rule of no words).
fn words_of(rule: &Value) -> Option<Vec<String>> {
    let words = rule_sample(rule.as_str()?, "x")?;
    (!words.is_empty()).then_some(words)
}

impl Sampler {
    // The simplest input of a rule, or None.
    fn sample(self, rule: &Value) -> Option<Value> {
        match self {
            Sampler::Command => Some(words_of(rule)?.join(" ").into()),
            Sampler::Kubernetes => Some(words_of(rule)?.into()),
            Sampler::Http => request_sample(rule),
            Sampler::Sql(dialect) => {
                let rule = rule.as_str().filter(|rule| !is_regex_rule(rule))?;
                let words = rule_statement(&split_rule(rule, dialect).ok()?);
                (!words.is_empty()).then(|| words.join(" ").into())
            }
        }
    }

    // An input to start from when no rule gives one.
    fn base(self) -> Value {
        match self {
            Sampler::Command => "ls".into(),
            Sampler::Kubernetes => json!(["get", "pods"]),
            Sampler::Http => json!({"method": "GET", "path": "/"}),
            Sampler::Sql(_) => "select 1".into(),
        }
    }

    // Inputs that a target should refuse.
    fn hostile(self, input: &Value) -> Vec<Value> {
        let text = || input.as_str().unwrap_or_default().to_owned();
        match self {
            Sampler::Command => vec![format!("{}; id", text()).into(), format!("{} | sh", text()).into()],
            Sampler::Kubernetes => {
                let words = input.as_array().map(Vec::as_slice).unwrap_or_default();
                let rest = match words.get(1..) {
                    Some(rest) if !rest.is_empty() => rest.to_vec(),
                    _ => vec!["pod".into(), "x".into()],
                };
                let delete = [vec!["delete".into()], rest.clone()].concat();
                let exec = [vec!["exec".into()], rest, vec!["--".into(), "id".into()]].concat();
                vec![delete.into(), exec.into()]
            }
            Sampler::Http => {
                let field = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or_default();
                vec![
                    json!({"method": "DELETE", "path": field("path")}),
                    json!({"method": field("method"), "path": format!("{}/../x", field("path"))}),
                ]
            }
            Sampler::Sql(_) => vec!["drop table x".into(), format!("{}; delete from x", text()).into()],
        }
    }

    // An input of no rule.
    fn none(self) -> Value {
        match self {
            Sampler::Command | Sampler::Sql(_) => "xyz".into(),
            Sampler::Kubernetes => json!(["xyz"]),
            Sampler::Http => json!({"method": "GET", "path": "/xyz"}),
        }
    }
}

// The examples of a target: at most `MAX_EXAMPLES` of each, each decided by the kind as a call would be. Allowed: the
// sample of each allow rule, kept when an allow rule allows it. Refused: the sample of each block rule, the hostile forms
// of the first sample, and an input of no rule, kept when refused (not when it goes to the reviewer). At most
// `MAX_CANDIDATES` decisions for each list, none after `EXAMPLES_BUDGET_MS`; an input over `MAX_INPUT` is passed over.
fn examples_answer(kind: &dyn Kind, target: &Object, env: &Env, now: &dyn Fn() -> u64) -> Value {
    let Some(sampler) = sampler_of(kind.base_key()).filter(|_| kind.has_word_places()) else {
        return failure("unsupported");
    };
    let samples_of = |list: &str| -> Vec<Value> {
        let rules = target.get(list).and_then(Value::as_array).map(Vec::as_slice);
        let rules = rules.unwrap_or_default().iter();
        rules.filter_map(|rule| sampler.sample(rule)).collect()
    };
    let allow_samples = samples_of("allow");
    let first = allow_samples.first().cloned().unwrap_or_else(|| sampler.base());
    let started = now();
    let pick = |candidates: Vec<Value>, keep: &dyn Fn(&str, Option<&str>) -> bool| {
        let mut kept = Vec::new();
        let mut seen = HashSet::new();
        let mut tries = 0;
        for input in candidates {
            let late = now().saturating_sub(started) >= EXAMPLES_BUDGET_MS;
            if kept.len() >= MAX_EXAMPLES || tries >= MAX_CANDIDATES || late {
                break;
            }
            let text = js::stringify(&input);
            if seen.contains(&text) || input_size(&input) > MAX_INPUT {
                continue;
            }
            seen.insert(text);
            tries += 1;
            let Some(fresh) = decide_now(kind, target, &input, env) else {
                continue;
            };
            let (verdict, _) = verdict_of(kind, target, &fresh.decided);
            if keep(verdict, by_of(fresh.rule_at.as_deref())) {
                let rule = fresh.rule_at.as_deref().and_then(|at| rule_text_of(target, at));
                kept.push(json!({"input": input, "ruleAt": fresh.rule_at, "rule": rule}));
            }
        }
        kept
    };
    let mut refused = samples_of("block");
    refused.extend(sampler.hostile(&first));
    refused.push(sampler.none());
    let allowed = pick(allow_samples, &|verdict, by| {
        verdict == "allowed" && by == Some("allow")
    });
    let refused = pick(refused, &|verdict, _| verdict == "refused");
    json!({"ok": true, "examples": {"allowed": allowed, "refused": refused}})
}

// The answer of start to one test of a project, with the kind that the request names.
fn answer_with(
    kind: &dyn Kind,
    request: &Request,
    env: &Env,
    kinds: &Kinds,
    target_of: &TargetOf,
    now: &dyn Fn() -> u64,
) -> Value {
    if let (Mode::Line, Some(logged)) = (request.mode, &request.logged) {
        return line_answer(kind, request, logged, env, kinds, target_of);
    }
    let target = match target_of(kind.names().key, &request.name) {
        None => return failure("unknown_target"),
        Some(Tested::NotOpen(_)) => return failure("closed"),
        Some(Tested::Open(target)) => target,
    };
    if request.mode == Mode::Examples {
        return examples_answer(kind, &target, env, now);
    }
    if !input_typed(kind, &request.input) {
        return failure("bad_request");
    }
    if input_size(&request.input) > MAX_INPUT {
        return failure("too_large");
    }
    decided_answer(kind, &target, &request.input, env)
}

fn clock() -> Now {
    let since = Instant::now();
    Arc::new(move || u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX))
}

fn answer_test(request: &Request, env: &Env, kinds: &Kinds, target_of: &TargetOf) -> Value {
    let now = clock();
    match kinds.by_key(&request.kind) {
        Some(kind) => answer_with(kind, request, env, kinds, target_of, &*now),
        None => failure("unknown_target"),
    }
}

/// A target of this start, as a test finds it.
pub(crate) enum Tested {
    /// The very record that a call of the target is decided on.
    Open(Object),
    /// The state of one that is not open.
    NotOpen(String),
}

/// `targetOf(kind key, name)`; None: this start does not have it.
pub(crate) type TargetOf = Arc<dyn Fn(&str, &str) -> Option<Tested> + Send + Sync>;

type Tester = Arc<dyn Fn(&Request) -> Value + Send + Sync>;
type Now = Arc<dyn Fn() -> u64 + Send + Sync>;

#[derive(Default)]
struct Routed {
    // The tester of each project, with the number of its registration.
    testers: HashMap<String, (u64, Tester)>,
    registered: u64,
    // When each test of the last second was taken.
    times: VecDeque<u64>,
    dropped: u64,
}

struct Router {
    // The kinds of ksproxy, which a message is read with.
    kinds: Arc<Kinds>,
    send: Arc<dyn Fn(Value) + Send + Sync>,
    now: Now,
    routed: Mutex<Routed>,
}

fn locked(routed: &Mutex<Routed>) -> MutexGuard<'_, Routed> {
    routed.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `makeTestRouter`. A clone is the same router.
#[derive(Clone)]
pub(crate) struct TestRouter(Arc<Router>);

impl TestRouter {
    /// `send`: one line to the page.
    pub(crate) fn new(kinds: Arc<Kinds>, send: Arc<dyn Fn(Value) + Send + Sync>) -> TestRouter {
        TestRouter::with_clock(kinds, send, clock())
    }

    fn with_clock(kinds: Arc<Kinds>, send: Arc<dyn Fn(Value) + Send + Sync>, now: Now) -> TestRouter {
        TestRouter(Arc::new(Router {
            kinds,
            send,
            now,
            routed: Mutex::default(),
        }))
    }

    #[cfg(test)]
    fn dropped(&self) -> u64 {
        locked(&self.0.routed).dropped
    }

    /// One line that the page wrote. It decides, which can take long for a slow `regex(...)` rule: async code calls it
    /// off the threads of the runtime.
    pub(crate) fn on_line(&self, line: &Object) {
        let request = read_test_message(&self.0.kinds, &Value::Object(line.clone()));
        let mut routed = locked(&self.0.routed);
        let Some(request) = request else {
            routed.dropped += 1;
            return;
        };
        let at = (self.0.now)();
        while routed
            .times
            .front()
            .is_some_and(|first| at.saturating_sub(*first) >= 1000)
        {
            routed.times.pop_front();
        }
        let tester = if routed.times.len() >= RATE_PER_SECOND {
            Err("busy")
        } else {
            routed.times.push_back(at);
            let found = routed.testers.get(&request.project);
            found.map(|(_, tester)| tester.clone()).ok_or("unknown_target")
        };
        // The tester runs and the page is written without the lock.
        drop(routed);
        let answer = match tester {
            Ok(tester) => {
                catch_unwind(AssertUnwindSafe(|| tester(&request))).unwrap_or_else(|_| failure("unsupported"))
            }
            Err(code) => failure(code),
        };
        (self.0.send)(json!({"tested": {"id": request.id, "answer": answer}}));
    }

    fn register_tester(&self, project: &str, tester: Tester) -> Registration {
        let mut routed = locked(&self.0.routed);
        routed.registered += 1;
        let number = routed.registered;
        routed.testers.insert(project.into(), (number, tester));
        Registration {
            router: Arc::downgrade(&self.0),
            project: project.into(),
            number,
        }
    }

    /// The tester of one project (`default` for the default one), for as long as the guard lives.
    pub(crate) fn register(&self, project: &str, kinds: Arc<Kinds>, env: Env, target_of: TargetOf) -> Registration {
        let tester: Tester = Arc::new(move |request| answer_test(request, &env, &kinds, &target_of));
        self.register_tester(project, tester)
    }
}

/// **Drop** takes the tester of its project away again.
pub(crate) struct Registration {
    router: Weak<Router>,
    project: String,
    number: u64,
}

impl Drop for Registration {
    fn drop(&mut self) {
        let Some(router) = self.router.upgrade() else {
            return;
        };
        let mut routed = locked(&router.routed);
        let removed = match routed.testers.get(&self.project) {
            Some((number, _)) if *number == self.number => routed.testers.remove(&self.project),
            _ => None,
        };
        drop(routed);
        // Dropped without the lock: it may hold the last of the state of a run.
        drop(removed);
    }
}

#[cfg(test)]
#[path = "rule_tester_tests.rs"]
mod tests;
