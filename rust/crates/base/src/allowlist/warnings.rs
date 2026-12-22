//! What a start and a check say about rules that are valid but may not do what the owner wants.

use super::Decision;
use super::engine::{Piece, compiles};
use super::pattern::{ascii, class_end, group_opener, holds, is, lazy_repeat_at, repeat_at, units};
use super::words::{is_regex_rule, regex_source, rule_sample};

const SLOW_PATTERN: &str = "this pattern can be very slow on some inputs";

/// Whether a pattern holds a back reference, or a repeat of a group that holds a repeat or `|`.
fn slow_pattern(source: &[u16]) -> bool {
    // Whether each open group is risky, the pattern itself first.
    let mut groups = vec![false];
    let mut i = 0;
    while i < source.len() {
        match ascii(source, i) {
            '\\' => {
                if matches!(ascii(source, i + 1), '1'..='9') || holds(source, i + 1, "k<") {
                    return true;
                }
                i += 2;
            }
            '[' => i = class_end(source, i) + 1,
            '(' => {
                groups.push(false);
                i += if is(source, i + 1, '?') { 2 } else { 1 };
            }
            ')' if groups.len() > 1 => {
                let risky = groups.pop().unwrap_or_default();
                let repeat = repeat_at(source, i + 1);
                if repeat > 0 && risky {
                    return true;
                }
                if let Some(parent) = groups.last_mut() {
                    *parent |= risky || repeat > 0;
                }
                i += 1 + repeat;
            }
            c => {
                let repeat = repeat_at(source, i);
                if let Some(top) = groups.last_mut() {
                    *top |= repeat > 0 || c == '|';
                }
                i += repeat.max(1);
            }
        }
    }
    false
}

/// The atoms of a pattern in order, a character, an escape, a class or a dot, each with whether a repeat without an upper
/// bound follows it. A group, `|`, `^`, `$` or a repeat after a group is None and ends a run of atoms.
fn pattern_items(source: &[u16]) -> Vec<Option<(&[u16], bool)>> {
    let mut items = Vec::new();
    let mut i = 0;
    while i < source.len() {
        let marker = match ascii(source, i) {
            '(' => group_opener(source, i, false),
            ')' | '|' | '^' | '$' => 1,
            _ => lazy_repeat_at(source, i),
        };
        if marker > 0 {
            items.push(None);
            i += marker;
            continue;
        }
        let end = match ascii(source, i) {
            '\\' => i + 2,
            '[' => class_end(source, i) + 1,
            _ => i + 1,
        };
        let repeat = lazy_repeat_at(source, end);
        // `{2,}` ends in a comma and a bracket, `{2,3}` and `{2}` do not.
        let length = repeat_at(source, end);
        let open = match ascii(source, end) {
            '*' | '+' => true,
            '{' => length > 1 && is(source, end + length - 2, ','),
            _ => false,
        };
        items.push(Some((source.get(i..end.min(source.len())).unwrap_or_default(), open)));
        i = end + repeat;
    }
    items
}

/// Whether two atoms can match the same character, tried on every ASCII character and two others.
fn overlap(a: &[u16], b: &[u16]) -> bool {
    let (Some(a), Some(b)) = (Piece::read(a, false), Piece::read(b, false)) else {
        return false;
    };
    (0..128)
        .chain([0xe9, 0xa0])
        .any(|unit| a.matches(unit) && b.matches(unit))
}

/// Two atoms in a row, each repeated without an upper bound, that can match the same character, such as `.*.*`.
fn adjacent_repeats(source: &[u16]) -> bool {
    let items = pattern_items(source);
    let mut pairs = items.iter().zip(items.iter().skip(1));
    pairs.any(|pair| matches!(pair, (Some((a, true)), Some((b, true))) if overlap(a, b)))
}

/// The warning of a regex rule that can be very slow.
pub fn rule_warning(rule: &str) -> Option<&'static str> {
    if !is_regex_rule(rule) {
        return None;
    }
    let source = regex_source(rule);
    let source_units = units(source);
    let slow = slow_pattern(&source_units) || (compiles(source) && adjacent_repeats(&source_units));
    slow.then_some(SLOW_PATTERN)
}

/// The warnings of slow rules, each with its place in the list `name`.
pub(crate) fn slow_warnings(name: &str, rules: &[String]) -> Vec<String> {
    let warnings = rules.iter().enumerate();
    warnings
        .filter_map(|(i, rule)| Some(format!("{name}[{i}]: {}", rule_warning(rule)?)))
        .collect()
}

pub fn allow_warnings(allow: &super::Allow) -> Vec<String> {
    match allow {
        super::Allow::Any => Vec::new(),
        super::Allow::Rules(rules) => slow_warnings("allow", rules),
    }
}

/// The warnings of the word rules that a field of the target stops: `decide_sample(words, rule, index)` decides the
/// sample of the rule, and a refusal with `needs` gives a warning.
pub fn field_warnings(
    allow: &super::Allow,
    mut decide_sample: impl FnMut(&[String], &str, usize) -> Decision,
) -> Vec<String> {
    let super::Allow::Rules(rules) = allow else {
        return Vec::new();
    };
    let mut warnings = Vec::new();
    for (i, rule) in rules.iter().enumerate() {
        let Some(words) = rule_sample(rule, "x") else {
            continue;
        };
        if let Decision::Refused(refused) = decide_sample(&words, rule, i)
            && let Some(needs) = refused.needs
        {
            warnings.push(format!("allow[{i}]: this rule never allows anything: {needs}"));
        }
    }
    warnings
}
