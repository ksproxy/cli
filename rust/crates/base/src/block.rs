//! src/block.js: the block list of a target. Its rules are in the language of the allow list, and a call that one of them
//! matches is refused, whatever the allow list holds. Every kind asks `block_refusal` right after the call is read into
//! words. An mcp rule can be an object, and the mcp kind builds a refusal of the same form in its own file.

use crate::allowlist::{
    Allow, Decision, MATCH_TIME, MAX_REGEX_INPUT, Mark, Refused, TOO_SLOW_SHORT, Trace, block_marks, can_be_tried,
    decide_by, has_negative_look, is_regex_rule, joined_length, match_named, match_rule, regex_source, rule_tokens,
    slow_warnings, trace_when_marking,
};
use crate::js;
use crate::text::clip;
use serde_json::Value;

const REST: &str = "...";
const STAR: &str = "*";
/// How much of a rule a refusal shows.
const RULE_CLIP: usize = 64;

/// The block list of a target as JSON holds it: none for a target without one. An error for a rule that is no text, which
/// no inventory gives: then nothing may be allowed.
pub fn read_block(value: Option<&Value>) -> Result<Vec<String>, String> {
    let Some(Value::Array(rules)) = value else {
        return Ok(Vec::new());
    };
    let rules = rules.iter().map(|rule| rule.as_str().map(str::to_owned));
    rules
        .collect::<Option<_>>()
        .ok_or_else(|| "a block rule must be a string".to_owned())
}

/// The refusal of the block rule at index `at`.
fn refusal(at: usize, reason: String, marks: impl FnOnce() -> Vec<Mark>) -> Decision {
    Decision::Refused(Refused {
        reason: format!("blocked for this target{reason}"),
        short: "blocked".to_owned(),
        blocked: true,
        trace: trace_when_marking(|| Trace::new("block", Some(at), marks())),
        ..Refused::default()
    })
}

/// `block_refusal_with` for most kinds, whose words a rule matches as they are.
pub fn block_refusal(args: &[String], block: &[String]) -> Option<Decision> {
    block_refusal_with(args, block, match_rule, |args, rule| match_named(args, rule, 0))
}

/// None, or the refusal of the first rule of the block list that matches `args`, the very words that the kind matches a
/// regex rule on. A regex rule is tried here, with a dot that also matches a line break; it counts as matching when it
/// runs out of time, when it cannot be tried, and when the words are longer than MAX_REGEX_INPUT, on which it is not
/// tried. A kind that tries two forms of one call (the http kinds, with and without +body) calls this once for each.
///
/// `matches(args, rule)` is the plain matcher of the kind for a word rule, and is never given a regex rule: never a
/// matcher that also judges names, flags, a program or an ending. `named(args, rule)` says which words a word rule names,
/// for the marks. The texts show the rule as the owner wrote it.
pub fn block_refusal_with(
    args: &[String],
    block: &[String],
    matches: impl Fn(&[String], &str) -> bool,
    named: impl Fn(&[String], &str) -> Option<Vec<bool>>,
) -> Option<Decision> {
    let too_long = joined_length(args) > MAX_REGEX_INPUT;
    for (i, rule) in block.iter().enumerate() {
        let anyway = |why: &str| {
            let rule = clip(rule, RULE_CLIP);
            let reason = format!(": the rule block[{i}] {rule} {why}, so it counts as matching");
            Some(refusal(i, reason, Vec::new))
        };
        let mut tried = None;
        let decision = if is_regex_rule(rule) {
            if too_long {
                let rule = clip(rule, RULE_CLIP);
                let reason = format!(
                    ": the command is longer than {MAX_REGEX_INPUT} characters, so the rule block[{i}] {rule} counts as \
                     matching"
                );
                return Some(refusal(i, reason, Vec::new));
            }
            // The group makes a dot match a line break too.
            let source = format!("(?s:{})", regex_source(rule));
            if !can_be_tried(&source) {
                return anyway("cannot be tried");
            }
            let dot_all = format!("regex({source})");
            let decision = decide_by(args, std::slice::from_ref(&dot_all), match_rule, false);
            tried = Some(dot_all);
            decision
        } else {
            decide_by(args, std::slice::from_ref(rule), &matches, false)
        };
        match decision {
            Decision::Allowed { .. } => {
                return Some(refusal(i, format!(" by the rule block[{i}]: {rule}"), || {
                    let named = if tried.is_none() { named(args, rule) } else { None };
                    block_marks(args, tried.as_deref(), &named.unwrap_or_default())
                }));
            }
            Decision::Refused(refused) if refused.short == TOO_SLOW_SHORT => {
                return anyway(&format!(
                    "took longer than {} ms on this command",
                    MATCH_TIME.as_millis()
                ));
            }
            Decision::Refused(_) => {}
        }
    }
    None
}

/// The block rules, for the line of the agent notes.
pub fn describe_block(block: &[String]) -> String {
    block.join("; ")
}

/// Whether the block token matches every word that the allow token matches, at one place. A star matches one word that
/// does not start with `-`: the word `*`, which `\*` matches, or a literal that does not start with `-`.
fn token_covers(block: &str, allow: &str) -> bool {
    block == allow || (block == STAR && allow != REST && !allow.starts_with('-'))
}

/// Whether the word rule of the block tokens matches every command that the word rule of the allow tokens matches. It may
/// say false when the answer is true, never true when it is false.
pub fn rule_covers(block: &[String], allow: &[String]) -> bool {
    let (fixed, open) = match block.split_last() {
        Some((last, fixed)) if last == REST => (fixed, true),
        _ => (block, false),
    };
    // Three dots in the allow rule are never covered at a place before the dots of the block rule: token_covers says so.
    if allow.len() < fixed.len() || (!open && allow.len() != fixed.len()) {
        return false;
    }
    fixed.iter().zip(allow).all(|(block, allow)| token_covers(block, allow))
}

/// Whether a rule is a regex rule that writes a negative look-around, `(?!` or `(?<!`, anywhere, also escaped. A regex
/// block rule is tried with a dot that also matches a line break, which matches more, but inside a negative look-around
/// more is less: so such a block rule may not block a command that the same text allows.
pub fn negative_look(rule: &str) -> bool {
    is_regex_rule(rule) && has_negative_look(regex_source(rule))
}

/// Whether two rules are the same text, once trimmed, and the block rule matches every command the allow rule matches.
fn same_text(a: &str, b: &str) -> bool {
    js::trim(a) == js::trim(b) && !negative_look(a)
}

fn word_tokens(rule: &str) -> Option<Vec<String>> {
    (!is_regex_rule(rule)).then(|| rule_tokens(rule))
}

/// `block_warnings_with` for the kinds whose rules are split at white space.
pub fn block_warnings(allow: &Allow, block: &[String]) -> Vec<String> {
    block_warnings_with(allow, block, word_tokens)
}

/// The warnings of start and check: the slow block rules, then the allow rules that a block rule makes dead.
/// `tokens_of(rule)` gives the tokens of a word rule as the kind matches them, or None for a rule not to judge.
pub fn block_warnings_with(
    allow: &Allow,
    block: &[String],
    tokens_of: impl Fn(&str) -> Option<Vec<String>>,
) -> Vec<String> {
    let mut warnings = slow_warnings("block", block);
    let Allow::Rules(allow) = allow else {
        return warnings;
    };
    let block_tokens: Vec<_> = block.iter().map(|rule| tokens_of(rule)).collect();
    for (i, rule) in allow.iter().enumerate() {
        let tokens = tokens_of(rule);
        let covering = block.iter().zip(&block_tokens).position(|(block, block_tokens)| {
            same_text(rule, block)
                || matches!((block_tokens, &tokens), (Some(block), Some(allow)) if rule_covers(block, allow))
        });
        if let Some(j) = covering {
            warnings.push(format!(
                "allow[{i}]: this rule never allows anything: block[{j}] blocks every command it matches"
            ));
        }
    }
    warnings
}

#[cfg(test)]
mod tests;
