//! src/kinds/engines/http-block.js: the block list of the three kinds on the http engine (http, elasticsearch and
//! rabbitmq). A block rule is a request line without an ending, or a `regex(...)` rule, and it sees the very words of
//! `request_words` that an allow rule sees.

use crate::pattern::pattern_warnings;
use ksp_base::allowlist::{Allow, Decision, allow_warnings, is_regex_rule, regex_source};
use ksp_base::block::{block_refusal_with, block_warnings_with, describe_block};
use ksp_base::checks::{Checked, InventoryError, check_block};
use ksp_base::http::matching::{match_request_named, match_request_rule};
use ksp_base::http::request::{BODY_WORD, Request, RequestOptions, read_request, request_words};
use ksp_base::http::rule::{rule_problem, split_rule};
use ksp_base::{Object, js};
use serde_json::{Value, json};

const NO_ENDING: &str = "a block rule takes no ending: it blocks the request whatever comes with it";
/// The method and the segment that stand in for * in the path of a rule, for the reader.
const ANY_METHOD: &str = "GET";
const ANY_SEGMENT: &str = "x";

/// The rules as `check_block` checks them; a word rule must also be a request line as allow takes it, with the options of
/// the kind, and take no ending. A regex rule is only compiled, by `check_block`.
pub fn check_http_block(entry: &Object, place: &str, example: &str, options: RequestOptions) -> Checked<Vec<String>> {
    let block = check_block(entry, place)?;
    let form = format!("a block rule is a method and a path, for example {example}, with no ending");
    for (i, rule) in block.iter().enumerate() {
        if is_regex_rule(rule) {
            continue;
        }
        let words = js::split_space(js::trim(rule));
        let after = words.get(2..).unwrap_or_default();
        let at = format!("{place}: block[{i}]");
        if after.iter().any(|word| word.starts_with('+')) {
            return Err(InventoryError(format!("{at}: {NO_ENDING}")));
        }
        let problem = if after.is_empty() {
            rule_problem(rule, &form, options)
        } else {
            Some(form.clone())
        };
        if let Some(problem) = problem {
            return Err(InventoryError(format!("{at}: {problem}")));
        }
    }
    Ok(block)
}

/// The index N of a warning or a refusal that names `allow[N]` or `block[N]`.
fn index_of(text: &str) -> usize {
    let digits = text.split_once('[').map_or("", |(_, after)| after);
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    digits.get(..end).and_then(|n| n.parse().ok()).unwrap_or(usize::MAX)
}

/// The index of the rule of a refusal of `block_refusal_with`.
fn block_index(refusal: &Decision) -> usize {
    match refusal {
        Decision::Refused(refused) => {
            let at = refused.reason.find("block[").map_or("", |at| &refused.reason[at..]);
            index_of(at)
        }
        Decision::Allowed { .. } => usize::MAX,
    }
}

/// None, or the refusal of the first rule of `block` that matches the request: of the words with the body word, and, when
/// the request has a body, of the words without it; of the two refusals, the one of the rule that comes first in the list,
/// and the one with the body word when it is the same rule.
pub fn http_block_refusal(request: &Request, block: &[String], options: RequestOptions) -> Option<Decision> {
    let words = request_words(request);
    let mut forms = vec![words.clone()];
    if request.body.is_some() {
        forms.push(words.into_iter().filter(|word| word != BODY_WORD).collect());
    }
    forms
        .iter()
        .filter_map(|form| {
            block_refusal_with(
                form,
                block,
                |args, rule| match_request_rule(args, rule, options),
                |args, rule| match_request_named(args, rule, options, 0),
            )
        })
        .reduce(|first, other| {
            if block_index(&other) < block_index(&first) {
                other
            } else {
                first
            }
        })
}

/// /(?:\\\+|\[\+\])(?:key|query):/i: a regex block rule that looks for an ending.
fn looks_for_ending(source: &str) -> bool {
    let lower = source.to_ascii_lowercase();
    ["\\+key:", "[+]key:", "\\+query:", "[+]query:"]
        .iter()
        .any(|found| lower.contains(found))
}

/// The warning of a word block rule whose path the reader refuses in every request that the rule matches.
fn path_warning(rule: &str, i: usize, options: RequestOptions) -> Option<String> {
    let split = split_rule(rule, options)?;
    let (method, segments) = split.words.split_first()?;
    let path: Vec<&str> = segments
        .iter()
        .filter(|word| *word != "...")
        .map(|word| {
            if word == "*" {
                ANY_SEGMENT
            } else {
                word.get(1..).unwrap_or_default()
            }
        })
        .collect();
    let method = if method == "*" { ANY_METHOD } else { method.as_str() };
    let input = json!({ "method": method, "path": format!("/{}", path.join("/")) });
    let refusal = read_request(&input, options).err()?;
    Some(format!(
        "block[{i}]: this rule never blocks anything: every request with this path is refused before any rule: {}",
        refusal.reason
    ))
}

/// The warnings of one block rule that never matches or matches less than it seems.
fn own_warnings(rule: &str, i: usize, options: RequestOptions) -> Vec<String> {
    if !is_regex_rule(rule) {
        return path_warning(rule, i, options).into_iter().collect();
    }
    let source = regex_source(rule);
    let ending = looks_for_ending(source).then(|| {
        format!(
            "block[{i}]: this pattern looks for +key: or +query:, which are part of a rule and never of the words of a \
             request; it matches only a path segment that holds it"
        )
    });
    ending.into_iter().chain(pattern_warnings(source, i, options)).collect()
}

/// The block list of a target: the texts of the list, or none where it is no list of texts.
fn block_of(target: &Object) -> Vec<String> {
    ksp_base::block::read_block(target.get("block")).unwrap_or_default()
}

/// The warnings of the rules, for start and check: first those of the block rules (the slow ones, then those of each
/// rule), in the order of the block rules; then those of allow (its own, then the rules that a block rule makes dead), in
/// the order of the allow rules.
pub fn http_rule_warnings(target: &Object, options: RequestOptions) -> Vec<String> {
    let block = block_of(target);
    // A list that nothing may be read from allows nothing, and there is no rule to warn about.
    let allow = Allow::read(target.get("allow").unwrap_or(&Value::Null)).unwrap_or_else(|_| Allow::Rules(Vec::new()));
    let tokens = |rule: &str| {
        (!is_regex_rule(rule))
            .then(|| split_rule(rule, options))
            .flatten()
            .map(|split| split.words)
    };
    let shared = block_warnings_with(&allow, &block, tokens);
    let (mut of_block, mut of_allow): (Vec<_>, Vec<_>) =
        shared.into_iter().partition(|warning| warning.starts_with("block["));
    of_block.extend(
        block
            .iter()
            .enumerate()
            .flat_map(|(i, rule)| own_warnings(rule, i, options)),
    );
    of_block.sort_by_key(|warning| index_of(warning));
    let mut all_allow = allow_warnings(&allow);
    all_allow.append(&mut of_allow);
    all_allow.sort_by_key(|warning| index_of(warning));
    of_block.append(&mut all_allow);
    of_block
}

/// The line of the agent notes after the allowed requests, in a list: none without a block list.
pub fn block_lines(target: &Object) -> Vec<String> {
    let block = target.get("block").and_then(Value::as_array).filter(|b| !b.is_empty());
    let Some(block) = block else {
        return Vec::new();
    };
    let rules: Vec<String> = block.iter().map(js::to_text).collect();
    vec![format!(
        "- Blocked requests: {} (refused whatever is allowed, and never sent to a reviewer)",
        describe_block(&rules)
    )]
}

/// The field of the record and of `list_targets`: `block` only when the list is not empty.
pub fn block_field(target: &Object) -> Option<Value> {
    target
        .get("block")
        .filter(|block| block.as_array().is_some_and(|b| !b.is_empty()))
        .cloned()
}
