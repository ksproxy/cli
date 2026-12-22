//! The decision of an allow list.

use super::marks::{Trace, refusal_trace, rule_marks, trace_when_marking};
use super::naming::{Slow, as_decision, match_named, matches_regex};
use super::words::{Refusal, is_regex_rule, match_words, rule_tokens};
use super::{MATCH_TIME, MAX_WAYS, NAMING_GUARD, TOO_SLOW_SHORT};
use crate::text::clip;
use serde_json::{Map, Value};

const TOO_LONG_SHORT: &str = "regex rule too long";
/// How much of a rule a refusal shows.
const RULE_CLIP: usize = 64;

/// The allow list of a target: everything, or the calls that a rule matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Allow {
    Any,
    Rules(Vec<String>),
}

impl Allow {
    /// The list of a target as JSON holds it. An error for anything else: such a target allows nothing.
    pub fn read(value: &Value) -> Result<Allow, String> {
        let wrong = || "allow must be \"any\" or an array of rule strings".to_owned();
        match value {
            Value::String(text) if text == "any" => Ok(Allow::Any),
            Value::Array(rules) => {
                let rules = rules.iter().map(|rule| rule.as_str().map(str::to_owned));
                rules.collect::<Option<_>>().map(Allow::Rules).ok_or_else(wrong)
            }
            _ => Err(wrong()),
        }
    }
}

/// A refused call. `unmatched`: no rule matched, so a reviewer may be asked. `blocked`: a rule of the block list matched.
/// `needs`: what the owner can set so that it is allowed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refused {
    pub reason: String,
    pub short: String,
    pub unmatched: bool,
    pub blocked: bool,
    pub needs: Option<String>,
    pub trace: Option<Trace>,
}

/// The answer to a call, with a trace when it was made while marking is on (`marked`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allowed { rule: String, trace: Option<Trace> },
    Refused(Refused),
}

impl Decision {
    pub fn is_allowed(&self) -> bool {
        matches!(self, Decision::Allowed { .. })
    }

    pub fn trace(&self) -> Option<&Trace> {
        match self {
            Decision::Allowed { trace, .. } | Decision::Refused(Refused { trace, .. }) => trace.as_ref(),
        }
    }

    /// The form of the JavaScript, with its keys in the same order.
    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        let mut put = |key: &str, value: Value| object.insert(key.to_owned(), value);
        put("allowed", self.is_allowed().into());
        match self {
            Decision::Allowed { rule, .. } => {
                put("rule", rule.as_str().into());
            }
            Decision::Refused(refused) => {
                if refused.blocked {
                    put("blocked", true.into());
                }
                put("reason", refused.reason.as_str().into());
                put("short", refused.short.as_str().into());
                if refused.unmatched {
                    put("unmatched", true.into());
                }
                if let Some(needs) = &refused.needs {
                    put("needs", needs.as_str().into());
                }
            }
        }
        if let Some(trace) = self.trace() {
            put("trace", trace.to_json());
        }
        object.into()
    }
}

fn shown(rule: &str) -> String {
    clip(rule, RULE_CLIP)
}

fn allowed_by_any() -> Decision {
    Decision::Allowed {
        rule: "any".to_owned(),
        trace: trace_when_marking(|| Trace::new("any", None, Vec::new())),
    }
}

/// The arguments that the stars and the `...` of a rule matched, or that a regex rule matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleDetail {
    pub star: Vec<String>,
    pub rest: Vec<String>,
    pub regex: bool,
}

/// None when the rule does not match the arguments.
pub fn match_rule_detail(args: &[String], rule: &str) -> Option<RuleDetail> {
    if is_regex_rule(rule) {
        return matches_regex(args, rule).then(|| RuleDetail {
            star: Vec::new(),
            rest: Vec::new(),
            regex: true,
        });
    }
    let found = match_words(args, &rule_tokens(rule))?;
    Some(RuleDetail {
        star: found.star,
        rest: found.rest,
        regex: false,
    })
}

pub fn match_rule(args: &[String], rule: &str) -> bool {
    match_rule_detail(args, rule).is_some()
}

/// The count of rules for the UP line of a target, None for "any". An mcp rule that is an object counts as one.
pub fn count_rules(rules: Option<usize>) -> String {
    match rules {
        None => "everything allowed".to_owned(),
        Some(0) => "no rules".to_owned(),
        Some(1) => "1 rule".to_owned(),
        Some(count) => format!("{count} rules"),
    }
}

pub fn describe_allow(allow: &Allow) -> String {
    match allow {
        Allow::Any => "any command".to_owned(),
        Allow::Rules(rules) => describe_rules(rules),
    }
}

fn describe_rules(rules: &[String]) -> String {
    if rules.is_empty() {
        return "nothing (empty allowlist)".to_owned();
    }
    rules.join("; ")
}

/// The decision of the first rule that matches.
pub fn decide(args: &[String], allow: &Allow) -> Decision {
    match allow {
        Allow::Any => allowed_by_any(),
        Allow::Rules(rules) => decide_by(args, rules, match_rule, true),
    }
}

/// `decide` for a kind whose words need a matching of their own. Its decisions have no marks, since this file does not
/// know its words.
pub fn decide_with(args: &[String], allow: &Allow, matches: impl Fn(&[String], &str) -> bool) -> Decision {
    match allow {
        Allow::Any => allowed_by_any(),
        Allow::Rules(rules) => decide_by(args, rules, matches, false),
    }
}

pub(crate) fn decide_by(
    args: &[String],
    rules: &[String],
    matches: impl Fn(&[String], &str) -> bool,
    with_marks: bool,
) -> Decision {
    let (found, slow, long) = as_decision(|| rules.iter().position(|rule| matches(args, rule)));
    let Some((at, rule)) = found.and_then(|at| Some((at, rules.get(at)?))) else {
        return unmatched_refusal(rules, &slow, &long);
    };
    Decision::Allowed {
        rule: rule.clone(),
        trace: trace_when_marking(|| {
            // The JavaScript asks for the place of the text of the rule, so a rule that stands twice has its first one.
            let at = rules.iter().position(|one| one == rule).unwrap_or(at);
            let marks = if with_marks {
                rule_marks(args, rule, None)
            } else {
                Vec::new()
            };
            Trace::new("allow", Some(at), marks)
        }),
    }
}

/// The refusal when no rule of the list matched: a regex rule that ran out of time, a regex rule whose naming used up the
/// count, an empty list, or not on the list.
fn unmatched_refusal(rules: &[String], slow: &[Slow], long: &[String]) -> Decision {
    let listed = format!(
        "not on the allowlist for this target. Allowed: {}",
        describe_rules(rules)
    );
    let (reason, short) = if let Some(Slow { rule, naming }) = slow.first() {
        let rule = shown(rule);
        let what = if *naming {
            format!(
                "The naming of the words of this decision took longer than {} ms, so the rule {rule} named nothing",
                NAMING_GUARD.as_millis()
            )
        } else {
            format!(
                "The rule {rule} took longer than {} ms on this command, so it was treated as not matching",
                MATCH_TIME.as_millis()
            )
        };
        (format!("{listed}. {what}"), TOO_SLOW_SHORT)
    } else if let Some(rule) = long.first() {
        (format!("{listed}. {}", too_long_text(rule)), "not on allowlist")
    } else if rules.is_empty() {
        (
            "the allowlist for this target is empty, so every command is refused".to_owned(),
            "allowlist is empty",
        )
    } else {
        (listed, "not on allowlist")
    };
    Decision::Refused(Refused {
        reason,
        short: short.to_owned(),
        unmatched: true,
        trace: trace_when_marking(|| Trace::new("none", None, Vec::new())),
        ..Refused::default()
    })
}

fn too_long_text(rule: &str) -> String {
    let rule = shown(rule);
    format!("The rule {rule} is too long or too open to name its words on this command, so it named nothing")
}

/// `decide_named_with` with the naming of this module, which most kinds use.
pub fn decide_named(
    args: &[String],
    allow: &Allow,
    check: impl Fn(&[String], &[bool], Option<&str>) -> Option<Refusal>,
) -> Decision {
    decide_named_with(args, allow, check, match_named)
}

/// `decide` for a kind whose built-in checks know which arguments a rule names. `check(args, named, rule)` gives None or
/// a refusal; `matches(args, rule, way)` gives, for each way of naming, 0, 1, 2 and on, whether it names each argument,
/// until None. A way whose check refuses is passed over, since a later way or rule may name the thing; the first such
/// refusal is given when no rule allows the call. A match that gives the same answer again ends the ways of that rule.
pub fn decide_named_with(
    args: &[String],
    allow: &Allow,
    check: impl Fn(&[String], &[bool], Option<&str>) -> Option<Refusal>,
    matches: impl Fn(&[String], &str, usize) -> Option<Vec<bool>>,
) -> Decision {
    let none = vec![false; args.len()];
    let rules = match allow {
        Allow::Any => {
            return match check(args, &none, None) {
                None => allowed_by_any(),
                Some(refusal) => refused(args, refusal, None),
            };
        }
        Allow::Rules(rules) => rules,
    };
    let mut first: Option<(Refusal, usize)> = None;
    let (found, slow, long) = as_decision(|| {
        for (at, rule) in rules.iter().enumerate() {
            let mut previous: Option<Vec<bool>> = None;
            for way in 0..MAX_WAYS {
                let Some(named) = matches(args, rule, way) else { break };
                if previous.as_ref() == Some(&named) {
                    break;
                }
                let Some(refusal) = check(args, &named, Some(rule)) else {
                    return Some((at, rule, named));
                };
                first.get_or_insert((refusal, at));
                previous = Some(named);
            }
        }
        None
    });
    if let Some((at, rule, named)) = found {
        return Decision::Allowed {
            rule: rule.clone(),
            trace: trace_when_marking(|| Trace::new("allow", Some(at), rule_marks(args, rule, Some(&named)))),
        };
    }
    let first = first.map(|(refusal, at)| (refusal, Some(at)));
    let Some((refusal, at)) = first.or_else(|| Some((check(args, &none, None)?, None))) else {
        return unmatched_refusal(rules, &slow, &long);
    };
    // A regex rule that was too slow to match or to name, or too long or too open to name its words: the refusal says so.
    let (more, short) = if let Some(Slow { rule, .. }) = slow.first() {
        let rule = shown(rule);
        (
            format!("The rule {rule} was too slow on this command, so it named nothing"),
            TOO_SLOW_SHORT,
        )
    } else if let Some(rule) = long.first() {
        (too_long_text(rule), TOO_LONG_SHORT)
    } else {
        return refused(args, refusal, at);
    };
    let said = Refusal {
        reason: format!("{}. {more}", refusal.reason),
        short: short.to_owned(),
        ..refusal
    };
    refused(args, said, at)
}

/// A refusal of a check, made under the rule at index `at`, as a decision.
fn refused(args: &[String], refusal: Refusal, at: Option<usize>) -> Decision {
    let trace = trace_when_marking(|| refusal_trace(args, &refusal, at));
    Decision::Refused(Refused {
        reason: refusal.reason,
        short: refusal.short,
        needs: refusal.needs,
        trace,
        ..Refused::default()
    })
}
