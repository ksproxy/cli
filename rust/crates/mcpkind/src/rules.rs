//! src/kinds/mcp/rules.js: the rules of an mcp target and its pinned arguments.
//!
//! A rule is a tool name, or `{ tool, arguments }`. Rules are read as the JSON they are, as a session file can have been
//! edited: where Node throws for such a rule, the function here gives the text of that error, and the caller refuses.

use ksp_base::allowlist::{
    self, Allow, Decision, MAX_REGEX_INPUT, Refused, TOO_SLOW_SHORT, Trace, is_regex_rule, match_rule_detail,
    regex_source, rule_warning, trace_when_marking, validate_rule,
};
use ksp_base::checks::{Checked, InventoryError, check_keys};
use ksp_base::shared::{MAX_JSON_DEPTH, too_deep};
use ksp_base::text::clip;
use ksp_base::{Object, block, js};
use serde_json::{Map, Value, json};
use std::borrow::Cow;

const MAX_NAMED: usize = 50;
const MAX_VALUE_CHARS: usize = 1000;
/// The most bytes of the arguments of a call, as JSON.
pub const MAX_ARGUMENT_BYTES: usize = 192 * 1024;
const REGEX_OPEN: &str = "regex(";
const LITERAL_STAR: &str = "\\*";
const CALL_KEYS: [&str; 2] = ["tool", "arguments"];
const PROTOTYPE_KEYS: [&str; 3] = ["__proto__", "constructor", "prototype"];
const MAX_ALLOWED_TEXT: usize = 1000;
/// What a regex rule may take, as the texts say it; Node's limit is 100 ms (rust/DIFFERENCES.md).
const MATCH_MILLIS: u128 = allowlist::MATCH_TIME.as_millis();

/// Where JavaScript throws: its message.
pub type Thrown = String;

fn fail<T>(text: String) -> Checked<T> {
    Err(InventoryError(text))
}

/// `TOOL_NAME`: /^[A-Za-z0-9_.-]{1,128}$/.
pub fn is_tool_name(name: &str) -> bool {
    (1..=128).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

fn is_argument_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && !name.starts_with(['.', '-'])
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

/// A value as compact JSON with the keys of every object sorted, cut once it passes `max` UTF-16 units. It keeps its
/// own stack, so that no value is too deep for it.
pub fn sorted_json(value: &Value, max: usize) -> String {
    enum Step<'a> {
        Value(&'a Value),
        Text(String),
    }
    let mut steps = vec![Step::Value(value)];
    // The text so far and its length in units, which is counted once.
    let (mut out, mut len) = (String::new(), 0);
    while let Some(step) = steps.pop() {
        if len > max {
            break;
        }
        let piece = match step {
            Step::Text(text) => text,
            // What a list or an object holds is put on the stack last first.
            Step::Value(Value::Array(items)) => {
                steps.push(Step::Text("]".to_owned()));
                for (i, child) in items.iter().enumerate().rev() {
                    steps.push(Step::Value(child));
                    if i > 0 {
                        steps.push(Step::Text(",".to_owned()));
                    }
                }
                "[".to_owned()
            }
            Step::Value(Value::Object(object)) => {
                let mut keys: Vec<(&String, &Value)> = object.iter().collect();
                keys.sort_by(|a, b| js::compare_units(a.0, b.0));
                steps.push(Step::Text("}".to_owned()));
                for (i, (key, child)) in keys.into_iter().enumerate().rev() {
                    let comma = if i > 0 { "," } else { "" };
                    let name = js::stringify(&Value::String(key.clone()));
                    steps.push(Step::Value(child));
                    steps.push(Step::Text(format!("{comma}{name}:")));
                }
                "{".to_owned()
            }
            Step::Value(plain) => js::stringify(plain),
        };
        len += js::len(&piece);
        out.push_str(&piece);
    }
    if len > max {
        js::slice(&out, 0, Some(max as i64))
    } else {
        out
    }
}

fn check_argument_name(name: &str, at: &str) -> Checked<()> {
    if PROTOTYPE_KEYS.contains(&name) {
        return fail(format!("{at}: \"{name}\" is not an argument name ksproxy takes"));
    }
    if !is_argument_name(name) {
        let shown = js::stringify(&clip(name, 64).into());
        return fail(format!(
            "{at}: {shown} must be an argument name of letters, digits and _ . - (at most 64 characters)"
        ));
    }
    Ok(())
}

fn value_problem(at: &str) -> InventoryError {
    InventoryError(format!(
        "{at}: must be a string of at most {MAX_VALUE_CHARS} characters, a number, true or false"
    ))
}

fn check_rule_value(value: &Value, at: &str) -> Checked<()> {
    let text = match value {
        Value::Number(_) | Value::Bool(_) => return Ok(()),
        Value::String(text) if js::len(text) <= MAX_VALUE_CHARS => text,
        _ => return Err(value_problem(at)),
    };
    if !js::trim(text).starts_with(REGEX_OPEN) {
        return Ok(());
    }
    if !is_regex_rule(text) {
        return fail(format!("{at}: regex(...) must be the whole value"));
    }
    if js::trim(regex_source(text)).is_empty() {
        return fail(format!("{at}: the regex pattern is empty"));
    }
    match validate_rule(text) {
        Ok(()) => Ok(()),
        Err(problem) => fail(format!("{at}: the {problem}")),
    }
}

/// The named arguments of a rule or the pinned ones: at most `MAX_NAMED`, each name checked, in the order of JavaScript.
fn check_named(value: &Value, at: &str, check_value: impl Fn(&Value, &str) -> Checked<()>) -> Checked<Object> {
    let Some(object) = value.as_object().filter(|object| object.len() <= MAX_NAMED) else {
        return fail(format!("{at}: must be an object of at most {MAX_NAMED} arguments"));
    };
    let object = js::object_order(object.clone());
    for (name, item) in &object {
        check_argument_name(name, at)?;
        check_value(item, &format!("{at}.{name}"))?;
    }
    Ok(object)
}

fn check_rule(rule: &Value, at: &str) -> Checked<Value> {
    let tool_problem = || {
        InventoryError(format!(
            "{at}: must be a tool name of letters, digits and _ . - (at most 128 characters), or {{\"tool\": NAME, \"arguments\": {{...}}}}"
        ))
    };
    let object = match rule {
        Value::String(name) if is_tool_name(name) => return Ok(rule.clone()),
        Value::Object(object) => object,
        _ => return Err(tool_problem()),
    };
    check_keys(object, &CALL_KEYS, at)?;
    let Some(tool) = object
        .get("tool")
        .and_then(Value::as_str)
        .filter(|tool| is_tool_name(tool))
    else {
        return fail(format!(
            "{at}: tool: must be a tool name of letters, digits and _ . - (at most 128 characters)"
        ));
    };
    let named = match object.get("arguments") {
        None => Object::new(),
        Some(named) => check_named(named, &format!("{at}: arguments"), check_rule_value)?,
    };
    Ok(json!({ "tool": tool, "arguments": named }))
}

fn check_rules(rules: &Value, place: &str, field: &str) -> Checked<Vec<Value>> {
    let Some(rules) = rules.as_array() else {
        return fail(format!(
            "{place}: {field}: must be a list of rules: a tool name, or {{\"tool\": NAME, \"arguments\": {{...}}}}"
        ));
    };
    rules
        .iter()
        .enumerate()
        .map(|(i, rule)| check_rule(rule, &format!("{place}: {field}[{i}]")))
        .collect()
}

/// The allow list of an inventory entry; "any" is refused.
pub fn check_mcp_allow(entry: &Object, place: &str) -> Checked<Vec<Value>> {
    match entry.get("allow") {
        None => Ok(Vec::new()),
        Some(allow) if allow == "any" => fail(format!(
            "{place}: allow: \"any\" is not supported for mcp targets; list the tools"
        )),
        Some(allow) => check_rules(allow, place, "allow"),
    }
}

/// The block list of an inventory entry.
pub fn check_mcp_block(entry: &Object, place: &str) -> Checked<Vec<Value>> {
    entry
        .get("block")
        .map_or_else(|| Ok(Vec::new()), |block| check_rules(block, place, "block"))
}

/// The pinned arguments of a target.
pub fn check_pinned(value: Option<&Value>, place: &str) -> Checked<Object> {
    let Some(value) = value else { return Ok(Object::new()) };
    check_named(value, &format!("{place}: arguments"), |item, at| match item {
        Value::Number(_) | Value::Bool(_) => Ok(()),
        Value::String(text) if js::len(text) <= MAX_VALUE_CHARS => Ok(()),
        _ => Err(value_problem(at)),
    })
}

/// `ruleTool(rule)`: the tool name of a rule; None is `undefined`.
pub fn rule_tool(rule: &Value) -> Result<Option<&Value>, Thrown> {
    match rule {
        Value::String(_) => Ok(Some(rule)),
        Value::Null => Err("Cannot read properties of null (reading 'tool')".to_owned()),
        _ => Ok(rule.get("tool")),
    }
}

/// A key and its value.
pub type Entry<'a> = (Cow<'a, str>, Cow<'a, Value>);

/// `Object.entries` of a value: the entries of an object in the order of JavaScript, those of the places of a list or a
/// text, none of a number or a boolean.
pub fn entries(value: Option<&Value>) -> Result<Vec<Entry<'_>>, Thrown> {
    let at = |i: usize| Cow::Owned(i.to_string());
    Ok(match value {
        None | Some(Value::Null) => return Err("Cannot convert undefined or null to object".to_owned()),
        Some(Value::Object(object)) => {
            let mut keys: Vec<Entry<'_>> = object
                .iter()
                .map(|(k, v)| (Cow::Borrowed(k.as_str()), Cow::Borrowed(v)))
                .collect();
            // Keys that are array indexes come first, by their number.
            keys.sort_by_key(|(key, _)| array_index(key).map_or((1, 0), |index| (0, index)));
            keys
        }
        Some(Value::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(i, v)| (at(i), Cow::Borrowed(v)))
            .collect(),
        Some(Value::String(text)) => {
            let units = js::Units::new(text);
            (0..units.len())
                .map(|i| (at(i), Cow::Owned(Value::String(units.text(i, i + 1)))))
                .collect()
        }
        Some(_) => Vec::new(),
    })
}

fn array_index(key: &str) -> Option<u32> {
    let index: u32 = key.parse().ok().filter(|index| *index < u32::MAX)?;
    (index.to_string() == key).then_some(index)
}

/// `ruleArguments(rule)`: `{}` for a text, else `rule.arguments`.
fn rule_arguments(rule: &Value) -> Result<Option<Cow<'_, Value>>, Thrown> {
    match rule {
        Value::String(_) => Ok(Some(Cow::Owned(Value::Object(Map::new())))),
        Value::Null => Err("Cannot read properties of null (reading 'arguments')".to_owned()),
        _ => Ok(rule.get("arguments").map(Cow::Borrowed)),
    }
}

/// The entries of the named arguments of a rule.
fn named(rule: &Value) -> Result<Vec<(String, Value)>, Thrown> {
    let arguments = rule_arguments(rule)?;
    let entries = entries(arguments.as_deref())?;
    Ok(entries
        .into_iter()
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect())
}

fn tool_text(rule: &Value) -> Result<String, Thrown> {
    Ok(rule_tool(rule)?.map_or_else(|| "undefined".to_owned(), js::to_text))
}

/// A rule as one line: the tool, then its named arguments as compact JSON.
pub fn describe_rule(rule: &Value) -> Result<String, Thrown> {
    let arguments = rule_arguments(rule)?;
    if entries(arguments.as_deref())?.is_empty() {
        // `ruleTool(rule)` alone is the value itself, which every reader here takes as text.
        return tool_text(rule);
    }
    let shown = arguments.as_deref().map_or_else(String::new, js::stringify);
    Ok(format!("{} {shown}", tool_text(rule)?))
}

/// A rule as a list shows it: `join` writes nothing for a tool name that is null or not there.
fn listed(rule: &Value) -> Result<String, Thrown> {
    let line = describe_rule(rule)?;
    let bare = line == "undefined" || line == "null";
    let no_name = bare && !rule.is_string() && rule_tool(rule)?.is_none_or(Value::is_null);
    Ok(if no_name { String::new() } else { line })
}

/// The rules of a list in one line, at most 1000 units.
pub fn describe_rules(allow: &[Value]) -> Result<String, Thrown> {
    if allow.is_empty() {
        return Ok("nothing (empty allowlist)".to_owned());
    }
    let shown = allow.iter().map(listed).collect::<Result<Vec<_>, _>>()?;
    Ok(clip(&shown.join("; "), MAX_ALLOWED_TEXT))
}

/// The warnings of the regex values of the rules that can be very slow; `field` names the list.
pub fn regex_warnings(rules: &[Value], field: &str) -> Result<Vec<String>, Thrown> {
    let mut warnings = Vec::new();
    for (i, rule) in rules.iter().enumerate() {
        for (name, value) in named(rule)? {
            if let Some(warning) = value.as_str().and_then(rule_warning) {
                warnings.push(format!("{field}[{i}].arguments.{name}: {warning}"));
            }
        }
    }
    Ok(warnings)
}

/// `===` of two JSON values: a list or an object is never the same one twice.
pub fn strict_equals(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::String(a), Value::String(b)) => a == b,
        _ => false,
    }
}

fn matches_value(actual: Option<&Value>, expected: &Value) -> bool {
    if expected == "*" {
        return actual.is_some();
    }
    let Some(actual) = actual else { return false };
    if expected == LITERAL_STAR {
        return actual == "*";
    }
    match expected.as_str() {
        Some(rule) if is_regex_rule(rule) => {
            let text = match actual {
                Value::String(text) => text.clone(),
                other => sorted_json(other, MAX_VALUE_CHARS + 1),
            };
            match_rule_detail(&[text], rule).is_some()
        }
        _ => strict_equals(actual, expected),
    }
}

fn matches(rule: &Value, tool: &str, args: &Object) -> Result<bool, Thrown> {
    if rule_tool(rule)?.and_then(Value::as_str) != Some(tool) {
        return Ok(false);
    }
    let arguments = rule_arguments(rule)?;
    let named = entries(arguments.as_deref())?;
    Ok(named
        .iter()
        .all(|(name, expected)| matches_value(args.get(name.as_ref()), expected)))
}

/// The first rule of `allow` that allows the tool with these arguments, and its place.
pub fn allowing_rule<'a>(allow: &'a Value, tool: &str, args: &Object) -> Result<Option<(usize, &'a Value)>, Thrown> {
    let rules = match allow {
        Value::Array(rules) => rules,
        Value::Null => return Err("Cannot read properties of null (reading 'find')".to_owned()),
        _ => return Err("allow.find is not a function".to_owned()),
    };
    for (i, rule) in rules.iter().enumerate() {
        if matches(rule, tool, args)? {
            return Ok(Some((i, rule)));
        }
    }
    Ok(None)
}

/// A block rule sees the tool name in any letter case.
fn same_tool(rule: &Value, tool: &str) -> Result<bool, Thrown> {
    let name = lower_name(rule_tool(rule)?, "ruleTool(...)")?;
    Ok(name == js::lower(tool))
}

/// `value.toLowerCase()` of a tool name, `what` being how the error names a value that has none.
fn lower_name(value: Option<&Value>, what: &str) -> Result<String, Thrown> {
    match value {
        Some(Value::String(name)) => Ok(js::lower(name)),
        None => Err("Cannot read properties of undefined (reading 'toLowerCase')".to_owned()),
        Some(Value::Null) => Err("Cannot read properties of null (reading 'toLowerCase')".to_owned()),
        Some(_) => Err(format!("{what}.toLowerCase is not a function")),
    }
}

/// `Number(text)` of JavaScript for a text that is not blank.
fn number_of_text(text: &str) -> f64 {
    let text = js::trim(text);
    let radix = text.get(..2).and_then(|head| match head {
        "0x" | "0X" => Some(16),
        "0o" | "0O" => Some(8),
        "0b" | "0B" => Some(2),
        _ => None,
    });
    if let Some(radix) = radix {
        return whole_number(text.get(2..).unwrap_or_default(), radix);
    }
    let (sign, rest) = match text.as_bytes().first() {
        Some(b'-') => (-1.0, text.get(1..).unwrap_or_default()),
        Some(b'+') => (1.0, text.get(1..).unwrap_or_default()),
        _ => (1.0, text),
    };
    if rest == "Infinity" {
        return sign * f64::INFINITY;
    }
    // Rust also reads "inf" and "nan", which JavaScript does not: only digits, one point and an exponent.
    let decimal = rest.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        && rest.bytes().all(|b| b.is_ascii_digit() || b".eE+-".contains(&b));
    let number = decimal.then(|| rest.parse::<f64>().ok()).flatten();
    number.map_or(f64::NAN, |number| sign * number)
}

/// The number of the digits of a radix that is a power of two, rounded to the nearest, half to even, as JavaScript does.
fn whole_number(digits: &str, radix: u32) -> f64 {
    let bits = radix.trailing_zeros();
    // The first 64 bits that count, how many bits follow them, and whether one of those is set.
    let (mut kept, mut shift, mut rest) = (0u64, 0i32, false);
    if digits.is_empty() {
        return f64::NAN;
    }
    for c in digits.chars() {
        let Some(digit) = c.to_digit(radix) else {
            return f64::NAN;
        };
        for i in (0..bits).rev() {
            let bit = u64::from((digit >> i) & 1);
            if kept >> 63 == 0 {
                kept = (kept << 1) | bit;
            } else {
                shift = shift.saturating_add(1);
                rest |= bit == 1;
            }
        }
    }
    // The last bit kept stands for all that follows: it is far below the 53 bits of the answer.
    ((kept | u64::from(rest)) as f64) * 2f64.powi(shift)
}

/// A plain value as a number: true is 1 and false 0, a text as `Number` reads it, a blank text none.
fn number_of(value: &Value) -> Result<f64, Thrown> {
    Ok(match value {
        Value::Number(number) => number.as_f64().unwrap_or(f64::NAN),
        Value::Bool(value) => f64::from(u8::from(*value)),
        Value::String(text) if js::trim(text).is_empty() => f64::NAN,
        Value::String(text) => number_of_text(text),
        Value::Null => return Err("Cannot read properties of null (reading 'trim')".to_owned()),
        _ => return Err("value.trim is not a function".to_owned()),
    })
}

/// Whether a value of the call is the value a block rule names, or a plain value of another type that a server may read
/// as it.
fn same_value(actual: &Value, expected: &Value) -> Result<bool, Thrown> {
    if strict_equals(actual, expected) {
        return Ok(true);
    }
    let same_type = matches!(
        (actual, expected),
        (Value::String(_), Value::String(_)) | (Value::Number(_), Value::Number(_)) | (Value::Bool(_), Value::Bool(_))
    );
    if !matches!(actual, Value::String(_) | Value::Number(_) | Value::Bool(_)) || same_type {
        return Ok(false);
    }
    if number_of(actual)? == number_of(expected)? {
        return Ok(true);
    }
    let (text, other) = if actual.is_string() {
        (actual, expected)
    } else {
        (expected, actual)
    };
    Ok(
        matches!((text, other), (Value::String(text), Value::Bool(other)) if js::lower(js::trim(text)) == other.to_string()),
    )
}

/// What a value of a block rule says of a value of the call.
#[derive(Clone, Copy, PartialEq)]
enum Seen {
    Matches,
    Not,
    // These count as matching.
    Slow,
    Long,
    Untried,
}

impl Seen {
    fn from(matches: bool) -> Seen {
        if matches { Seen::Matches } else { Seen::Not }
    }
}

fn block_value(actual: Option<&Value>, expected: &Value) -> Result<Seen, Thrown> {
    let Some(actual) = actual.filter(|actual| !actual.is_null() && expected != "*") else {
        return Ok(Seen::Matches);
    };
    if expected == LITERAL_STAR {
        return Ok(Seen::from(same_value(actual, &json!("*"))?));
    }
    let Some(rule) = expected.as_str().filter(|rule| is_regex_rule(rule)) else {
        return Ok(Seen::from(same_value(actual, expected)?));
    };
    let text = match actual {
        Value::String(text) => text.clone(),
        other => sorted_json(other, MAX_VALUE_CHARS + 1),
    };
    if js::len(&text) > MAX_REGEX_INPUT {
        return Ok(Seen::Long);
    }
    // Its pattern inside (?s:...), so that a dot also matches a line break.
    let tried = format!("regex((?s:{}))", regex_source(rule));
    if validate_rule(&tried).is_err() {
        return Ok(Seen::Untried);
    }
    Ok(match allowlist::decide(&[text], &Allow::Rules(vec![tried])) {
        Decision::Allowed { .. } => Seen::Matches,
        Decision::Refused(refused) if refused.short == TOO_SLOW_SHORT => Seen::Slow,
        Decision::Refused(_) => Seen::Not,
    })
}

/// The reason why the block rule `i` matches the call, or None.
fn block_reason(rule: &Value, i: usize, tool: &str, args: &Object) -> Result<Option<String>, Thrown> {
    if !same_tool(rule, tool)? {
        return Ok(None);
    }
    let mut counted = None;
    for (name, expected) in named(rule)? {
        let seen = block_value(args.get(&name), &expected)?;
        if seen == Seen::Not {
            return Ok(None);
        }
        if seen != Seen::Matches && counted.is_none() {
            let shown = clip(&describe_rule(rule)?, 64);
            counted = Some(match seen {
                Seen::Slow => format!(
                    "blocked for this target: the rule block[{i}] {shown} took longer than {MATCH_MILLIS} ms on the argument {name}, so it counts as matching"
                ),
                Seen::Long => format!(
                    "blocked for this target: the argument {name} is longer than {MAX_REGEX_INPUT} characters, so the rule block[{i}] {shown} counts as matching"
                ),
                _ => format!(
                    "blocked for this target: the rule block[{i}] {shown} cannot be tried, so it counts as matching"
                ),
            });
        }
    }
    match counted {
        Some(reason) => Ok(Some(reason)),
        None => Ok(Some(format!(
            "blocked for this target by the rule block[{i}]: {}",
            describe_rule(rule)?
        ))),
    }
}

/// The trace of an MCP decision: it has no words, so no marks.
fn trace_of(by: &'static str, at: Option<usize>) -> Option<Trace> {
    trace_when_marking(|| Trace::new(by, at, Vec::new()))
}

fn refused(reason: impl Into<String>, short: &str) -> Refused {
    Refused {
        reason: reason.into(),
        short: short.to_owned(),
        unmatched: false,
        blocked: false,
        needs: None,
        trace: None,
    }
}

fn refused_box(reason: impl Into<String>, short: &str) -> Box<Refused> {
    Box::new(refused(reason, short))
}

/// The refusal of the first rule of `block` that matches the call. A block that is no list has no rules.
pub fn blocked_call(block: Option<&Value>, tool: &str, args: &Object) -> Result<Option<Refused>, Thrown> {
    let Some(rules) = block.and_then(Value::as_array) else {
        return Ok(None);
    };
    for (i, rule) in rules.iter().enumerate() {
        if let Some(reason) = block_reason(rule, i, tool, args)? {
            return Ok(Some(Refused {
                blocked: true,
                trace: trace_of("block", Some(i)),
                ..refused(reason, "blocked")
            }));
        }
    }
    Ok(None)
}

/// Whether a block rule blocks every call of its tool: it names no argument, or only *.
fn blocks_whole(rule: &Value) -> Result<bool, Thrown> {
    Ok(named(rule)?.iter().all(|(_, value)| value == "*"))
}

/// Whether a rule of `block` blocks every call of the tool.
pub fn blocks_tool(block: Option<&Value>, tool: &str) -> Result<bool, Thrown> {
    for rule in block.and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
        if blocks_whole(rule)? && same_tool(rule, tool)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the block rule matches every call that the allow rule allows. It reads of the allow rule what Node reads, in
/// its order: the arguments, the tool, and the entries only where the block rule names a value.
fn covers(block_rule: &Value, allow_rule: &Value) -> Result<bool, Thrown> {
    let arguments = rule_arguments(allow_rule)?;
    let tool = rule_tool(allow_rule)?;
    let name = lower_name(rule_tool(block_rule)?, "ruleTool(...)")?;
    if name != lower_name(tool, "tool")? {
        return Ok(false);
    }
    for (name, value) in named(block_rule)? {
        if value == "*" {
            continue;
        }
        let allowed = entries(arguments.as_deref())?;
        let negative = value.as_str().is_some_and(block::negative_look);
        if negative
            || !allowed
                .iter()
                .any(|(n, v)| n.as_ref() == name && strict_equals(v, &value))
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The warnings of start and check: the slow regex values of the block rules, then each allow rule that a block rule
/// makes dead.
pub fn mcp_block_warnings(allow: &[Value], block: &[Value]) -> Result<Vec<String>, Thrown> {
    let mut dead = Vec::new();
    for (i, rule) in allow.iter().enumerate() {
        for (j, block_rule) in block.iter().enumerate() {
            if covers(block_rule, rule)? {
                dead.push(format!(
                    "allow[{i}]: this rule never allows anything: block[{j}] blocks every call it matches"
                ));
                break;
            }
        }
    }
    let mut warnings = regex_warnings(block, "block")?;
    warnings.append(&mut dead);
    Ok(warnings)
}

/// A call as the tool gets it.
pub struct Call {
    pub tool: String,
    pub arguments: Object,
}

impl std::fmt::Debug for Call {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The arguments of a call can hold anything, a secret too.
        write!(f, "Call {{ tool: {:?}, arguments: *** }}", self.tool)
    }
}

/// The call of an input, `{ tool, arguments }`, or its refusal.
pub fn read_call(input: &Value) -> Result<Call, Box<Refused>> {
    let Some(input) = input.as_object() else {
        return Err(refused_box(
            "the call must be an object with tool and arguments",
            "invalid call",
        ));
    };
    // The first of the other keys in the order of JavaScript.
    let others = input.keys().filter(|key| !CALL_KEYS.contains(&key.as_str()));
    if let Some(extra) = others.min_by_key(|key| array_index(key).map_or((1, 0), |index| (0, index))) {
        let shown = js::stringify(&clip(extra, 64).into());
        return Err(refused_box(
            format!("the call has the unknown field {shown}; give tool and arguments"),
            "invalid call",
        ));
    }
    let (tool, arguments) = (input.get("tool"), input.get("arguments"));
    let Some(tool) = tool.and_then(Value::as_str).filter(|tool| is_tool_name(tool)) else {
        return Err(refused_box(
            "tool must be the name of a tool of this MCP server: letters, digits and _ . -",
            "invalid tool name",
        ));
    };
    let arguments = match arguments {
        None | Some(Value::Null) => {
            return Ok(Call {
                tool: tool.to_owned(),
                arguments: Object::new(),
            });
        }
        Some(arguments) => arguments,
    };
    let Some(object) = arguments.as_object() else {
        return Err(refused_box("arguments must be a JSON object", "invalid arguments"));
    };
    if too_deep(arguments, MAX_JSON_DEPTH) {
        return Err(refused_box(
            format!("the arguments are nested more than {MAX_JSON_DEPTH} levels deep"),
            "arguments too deep",
        ));
    }
    if js::stringify(arguments).len() > MAX_ARGUMENT_BYTES {
        return Err(refused_box(
            format!("the arguments are larger than {MAX_ARGUMENT_BYTES} bytes of JSON"),
            "arguments too large",
        ));
    }
    Ok(Call {
        tool: tool.to_owned(),
        arguments: object.clone(),
    })
}

/// The decision on one call of a target: the call read, the block list, a pinned argument given another value, the
/// allow list.
pub fn decide_call(target: &Object, input: &Value) -> Result<Decision, Thrown> {
    let call = match read_call(input) {
        Ok(call) => call,
        Err(refusal) => {
            return Ok(Decision::Refused(Refused {
                trace: trace_of("reader", None),
                ..*refusal
            }));
        }
    };
    let (tool, given) = (call.tool.as_str(), call.arguments);
    let pinned = match target.get("arguments") {
        None | Some(Value::Null) => Vec::new(),
        Some(pinned) => entries(Some(pinned))?,
    };
    let mut args = given.clone();
    for (name, value) in &pinned {
        args.insert(name.clone().into_owned(), value.clone().into_owned());
    }
    if let Some(blocked) = blocked_call(target.get("block"), tool, &args)? {
        return Ok(Decision::Refused(blocked));
    }
    let differs = pinned
        .iter()
        .find(|(name, value)| given.get(name.as_ref()).is_some_and(|g| !strict_equals(g, value)));
    if let Some((name, value)) = differs {
        let reason = format!(
            "the argument {name} is fixed to {} for this target; leave it out",
            js::stringify(value)
        );
        let trace = trace_of("check", None);
        return Ok(Decision::Refused(Refused {
            trace,
            ..refused(reason, "fixed argument differs")
        }));
    }
    let allow = target.get("allow");
    let empty = match allow {
        None => return Err("Cannot read properties of undefined (reading 'length')".to_owned()),
        Some(Value::Null) => return Err("Cannot read properties of null (reading 'length')".to_owned()),
        Some(Value::Array(rules)) => rules.is_empty(),
        Some(Value::String(text)) => text.is_empty(),
        Some(Value::Object(object)) => object.get("length").and_then(Value::as_f64) == Some(0.0),
        Some(_) => false,
    };
    if empty {
        let reason = "the allowlist for this target is empty, so every call is refused";
        let trace = trace_of("none", None);
        return Ok(Decision::Refused(Refused {
            trace,
            ..refused(reason, "allowlist is empty")
        }));
    }
    let allow = allow.unwrap_or(&Value::Null);
    if let Some((at, rule)) = allowing_rule(allow, tool, &args)? {
        // `indexOf`: the first place of the same text, or of the object itself.
        let rules = allow.as_array().map_or(&[][..], Vec::as_slice);
        let at = if rule.is_string() {
            rules.iter().position(|one| one == rule).unwrap_or(at)
        } else {
            at
        };
        return Ok(Decision::Allowed {
            rule: describe_rule(rule)?,
            trace: trace_of("allow", Some(at)),
        });
    }
    let rules = allow.as_array().map_or(&[][..], Vec::as_slice);
    let mut named = false;
    for rule in rules {
        if rule_tool(rule)?.and_then(Value::as_str) == Some(tool) {
            named = true;
            break;
        }
    }
    let with = if named { " with these arguments" } else { "" };
    let reason = format!("no rule allows {tool}{with}. Allowed: {}", describe_rules(rules)?);
    let trace = trace_of("none", None);
    Ok(Decision::Refused(Refused {
        trace,
        ..refused(reason, "not on allowlist")
    }))
}

#[cfg(test)]
mod tests;
