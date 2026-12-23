//! src/allowlist.js: the rules that allow a call.
//!
//! The JavaScript refuses a rule whose pattern has a group with the flag `i`, such as `(?i:drop)`, on Node.js 24 and 25,
//! whose engine can miss what it matches. The engine here does not, so nothing here refuses it.

mod decide;
mod engine;
mod kept;
mod marks;
mod naming;
mod pattern;
mod places;
mod warnings;
mod ways;
mod words;

#[cfg(test)]
pub(crate) mod tests;

pub(crate) use decide::decide_by;
pub use decide::{
    Allow, Decision, Refused, RuleDetail, count_rules, decide, decide_named, decide_named_with, decide_with,
    describe_allow, match_rule, match_rule_detail,
};
#[cfg(test)]
pub(crate) use engine::faults::with_a_faulty_engine;
pub(crate) use engine::{can_be_tried, compiles};
pub(crate) use marks::block_marks;
pub use marks::{Mark, Trace, marked, reader_trace, refusal_trace, trace_when_marking, with_at, word_marks};
pub(crate) use naming::joined_length;
pub use naming::{group_places, match_named};
pub use pattern::LOOKAROUNDS;
pub(crate) use places::has_negative_look;
pub use places::{named_in_pattern, naming_readings, written_in_pattern};
pub(crate) use warnings::slow_warnings;
pub use warnings::{allow_warnings, field_warnings, rule_warning};
pub use ways::run_ways;
pub use words::{
    AllowError, Refusal, WordMatch, check_raw_ssh_command, is_regex_rule, is_safe_token, match_words, not_text,
    plain_words_refusal, regex_source, rule_sample, rule_tokens, split_command, tokenize_ssh_command, validate_rule,
};

use std::time::Duration;

/// The most UTF-16 units of the words of a call, joined by spaces, that a regex rule is tried on.
pub const MAX_REGEX_INPUT: usize = 1000;
/// The short text of a refusal for a regex rule that ran out of time.
pub const TOO_SLOW_SHORT: &str = "regex rule too slow";
/// The time limit of one match. Node has 100 ms, and this engine needs up to four times as long for a heavy pattern.
pub const MATCH_TIME: Duration = Duration::from_millis(400);
/// The time limit of the run that finds the places of the groups of a regex rule that decided.
const GROUPS_TIME: Duration = Duration::from_millis(80);
/// The time limit of all the naming of one decision: a guard against a pattern that backtracks.
const NAMING_GUARD: Duration = Duration::from_millis(1000);
/// The most ways of naming that one rule gives, and that a decision tries.
const MAX_WAYS: usize = 8;
