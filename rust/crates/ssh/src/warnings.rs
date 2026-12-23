//! The warnings of `start` and `check` for the rules of an ssh target (`ruleWarnings` of src/kinds/ssh/index.js).

use ksp_base::allowlist::{
    Allow, MAX_REGEX_INPUT, allow_warnings, is_regex_rule, is_safe_token, named_in_pattern, regex_source, rule_tokens,
};
use ksp_base::{block, js};
use std::collections::BTreeSet;

pub const NEEDS_INIT: &str = "a word with characters other than letters, digits and _ @ % + = : , . / - needs \"init\" on a target with jumps, for example \"init\": [\"sh\"], because each server on the way would read it";

/// The control characters that a command may not hold: C0 but tab, DEL and C1.
fn holds_control(rule: &str) -> bool {
    // White space cuts a rule into its words, so of these none is left in a word.
    rule_tokens(rule)
        .iter()
        .any(|word| word.chars().any(|c| c.is_control() && c != '\t'))
}

/// The length of the opener of a group that `rest` starts with: `(`, `(?:`, `(?=`, `(?!`, `(?<=`, `(?<!`, `(?<name>`
/// or a group of flags such as `(?i:` or `(?i-s:`.
fn opener_length(rest: &str) -> usize {
    let Some(asked) = rest.strip_prefix("(?") else {
        return 1;
    };
    if asked.starts_with([':', '=', '!']) {
        return 3;
    }
    if let Some(named) = asked.strip_prefix('<') {
        if named.starts_with(['=', '!']) {
            return 4;
        }
        let name = named.split('>').next().unwrap_or_default();
        let first = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '$');
        let whole = name.len() < named.len() && name.chars().all(|c| js::is_word(c) || c == '$');
        return if first && whole { name.len() + 4 } else { 1 };
    }
    flags_length(asked).map_or(1, |length| length + 2)
}

/// The length of `[a-z]*(?:-[a-z]*)?:` at the start.
fn flags_length(rest: &str) -> Option<usize> {
    let after = |text: &str| text.trim_start_matches(|c: char| c.is_ascii_lowercase()).len();
    let mut left = after(rest);
    if let Some(off) = rest.get(rest.len() - left..)?.strip_prefix('-') {
        left = after(off);
    }
    let length = rest.len() - left;
    rest.get(length..)?.starts_with(':').then_some(length + 1)
}

/// Passes a class whose `[` was read: up to the `]` that no backslash stands before.
fn pass_class(rest: &str) -> &str {
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            ']' => break,
            '\\' => {
                chars.next();
            }
            _ => {}
        }
    }
    chars.as_str()
}

/// The words that the pattern may write, as the shared naming reads a word: each run of written characters, outside
/// classes, between the things that a written word never holds. A character is written as it is, when it is not regex
/// syntax, or after a backslash; a bare "." stays in the run, as the naming lets it write a dot.
fn pattern_words(source: &str) -> BTreeSet<String> {
    let mut words = BTreeSet::new();
    let mut word = String::new();
    let mut rest = source;
    loop {
        let here = rest;
        let mut chars = here.chars();
        let Some(c) = chars.next() else { break };
        rest = chars.as_str();
        let written = match c {
            '\\' => {
                let next = chars.next().filter(|n| !n.is_ascii_alphanumeric() && *n != ' ');
                rest = chars.as_str();
                next
            }
            '[' => {
                rest = pass_class(rest);
                None
            }
            '(' => {
                rest = here.get(opener_length(here)..).unwrap_or_default();
                None
            }
            '^' | '$' | '*' | '+' | '?' | ')' | ']' | '{' | '}' | '|' | ' ' => None,
            c => Some(c),
        };
        match written {
            Some(c) => word.push(c),
            None => {
                words.insert(std::mem::take(&mut word));
            }
        }
    }
    words.insert(word);
    words
}

/// Whether the pattern may name a word that is not plain: one of its words that is not plain has a place where it
/// stands alone, as the reader of the naming itself sees it.
fn writes_not_plain(source: &str) -> bool {
    pattern_words(source)
        .iter()
        .any(|word| !word.is_empty() && !is_safe_token(word) && named_in_pattern(word, source) == Some(true))
}

/// Whether every word of a word rule but `*` and `...` is plain.
pub fn rule_is_plain(rule: &str) -> bool {
    let words = rule_tokens(rule);
    let plain = |word: &String| word == "*" || word == "..." || is_safe_token(word);
    !words.is_empty() && words.iter().all(plain)
}

/// The warning of one allow rule. `jumped_only`: the target has jumps and no init, so a word that is not plain is
/// refused there even when a rule names it.
fn allow_warning(rule: &str, i: usize, jumped_only: bool) -> Option<String> {
    let regex = is_regex_rule(rule);
    if !regex && holds_control(rule) {
        return Some(format!(
            "allow[{i}]: this rule never allows anything: it holds a control character, and a command with a control character is refused"
        ));
    }
    if !jumped_only {
        return None;
    }
    if !regex {
        return (!rule_is_plain(rule)).then(|| format!("allow[{i}]: this rule never allows anything: {NEEDS_INIT}"));
    }
    writes_not_plain(regex_source(rule)).then(|| {
        format!(
            "allow[{i}]: a command with characters other than letters, digits and _ @ % + = : , . / - that this rule allows is refused on a target with jumps without \"init\"; add \"init\", for example \"init\": [\"sh\"], because each server on the way would read it"
        )
    })
}

/// A piece of a pattern.
enum Piece {
    Literal(char),
    /// `look`: a look-around, which writes nothing.
    Group {
        look: bool,
        alternatives: Vec<Vec<Item>>,
    },
    Anchor,
    /// A class, a dot, any other escape.
    Other,
}

/// A piece with the least number of times its quantifier lets it match.
struct Item {
    piece: Piece,
    least: u64,
}

/// The least number of matches of the quantifier that `rest` starts with, and what follows it.
fn quantifier(rest: &str) -> (u64, &str) {
    let (least, after) = match rest.chars().next() {
        Some('*' | '?') => (0, rest.get(1..)),
        Some('+') => (1, rest.get(1..)),
        Some('{') => match braces(rest) {
            Some((least, after)) => (least, Some(after)),
            None => return (1, rest),
        },
        _ => return (1, rest),
    };
    let after = after.unwrap_or_default();
    (least, after.strip_prefix('?').unwrap_or(after))
}

/// `{N}`, `{N,}` or `{N,M}` at the start: N, and what follows.
fn braces(rest: &str) -> Option<(u64, &str)> {
    let (inner, after) = rest.strip_prefix('{')?.split_once('}')?;
    let (least, most) = inner.split_once(',').unwrap_or((inner, ""));
    let digits = |text: &str| text.chars().all(js::is_digit);
    let written = !least.is_empty() && digits(least) && digits(most);
    // Only 0, 1 and more than 1 make a difference.
    written.then(|| (least.parse().unwrap_or(u64::MAX), after))
}

/// Reads the alternatives of a pattern (it compiles) up to the end or the `)` of its group; gives what follows.
fn alternatives(source: &str) -> (Vec<Vec<Item>>, &str) {
    let mut done = Vec::new();
    let mut items: Vec<Item> = Vec::new();
    let mut rest = source;
    loop {
        let mut chars = rest.chars();
        let Some(c) = chars.next().filter(|c| *c != ')') else {
            break;
        };
        rest = chars.as_str();
        let piece = match c {
            '|' => {
                done.push(std::mem::take(&mut items));
                continue;
            }
            '(' => {
                let (look, inside) = group_opener(rest);
                let (alternatives, after) = alternatives(inside);
                rest = after.strip_prefix(')').unwrap_or(after);
                Piece::Group { look, alternatives }
            }
            '[' => {
                rest = pass_class(rest.strip_prefix('^').unwrap_or(rest));
                Piece::Other
            }
            '\\' => {
                let (piece, after) = escape(rest);
                rest = after;
                piece
            }
            '^' | '$' => Piece::Anchor,
            '.' => Piece::Other,
            c => Piece::Literal(c),
        };
        let (least, after) = quantifier(rest);
        rest = after;
        items.push(Item { piece, least });
    }
    done.push(items);
    (done, rest)
}

/// After a `(`: whether it opens a look-around, and what follows the opener.
fn group_opener(rest: &str) -> (bool, &str) {
    let Some(asked) = rest.strip_prefix('?') else {
        return (false, rest);
    };
    let look = ["=", "!", "<=", "<!"].iter().find_map(|sign| asked.strip_prefix(sign));
    if let Some(inside) = look {
        return (true, inside);
    }
    let named = asked.strip_prefix('<').and_then(|named| named.split_once('>'));
    let inside = named.map(|(_, inside)| inside);
    let inside = inside.or_else(|| asked.get(flags_length(asked)?..));
    (false, inside.unwrap_or(rest))
}

/// After a backslash: what the escape stands for, and what follows it.
fn escape(rest: &str) -> (Piece, &str) {
    let hex = |digits: usize| {
        let written = rest.get(1..=digits)?;
        written.chars().all(|c| c.is_ascii_hexdigit()).then_some(digits + 1)
    };
    let mut chars = rest.chars();
    let first = chars.next();
    let longer = match first {
        Some('x') => hex(2),
        Some('u') => hex(4),
        Some('c') => chars.clone().next().filter(char::is_ascii_alphabetic).map(|_| 2),
        Some('k') => rest
            .get(1..)
            .filter(|name| name.starts_with('<'))
            .and_then(|name| name.find('>'))
            .map(|end| end + 2),
        _ => None,
    };
    if let Some(length) = longer {
        return (Piece::Other, rest.get(length..).unwrap_or_default());
    }
    let piece = match first {
        Some('t') => Piece::Literal('\t'),
        Some('n') => Piece::Literal('\n'),
        Some('r') => Piece::Literal('\r'),
        Some(c) if !c.is_ascii_alphanumeric() => Piece::Literal(c),
        _ => Piece::Other,
    };
    (piece, chars.as_str())
}

impl Item {
    /// The one alternative of a group that every match goes through.
    fn required(&self) -> Option<&[Item]> {
        match &self.piece {
            Piece::Group {
                look: false,
                alternatives,
            } if self.least >= 1 => match alternatives.as_slice() {
                [one] => Some(one),
                _ => None,
            },
            _ => None,
        }
    }

    fn writes(&self, chars: &[char]) -> bool {
        self.least >= 1 && matches!(&self.piece, Piece::Literal(c) if chars.contains(c))
    }
}

/// The runs of items that every match of the pattern goes through: `run`, and inside it, again and again, the one
/// alternative of a group that must match at least once.
fn required_runs<'a>(run: &'a [Item], runs: &mut Vec<&'a [Item]>) {
    runs.push(run);
    for inner in run.iter().filter_map(Item::required) {
        required_runs(inner, runs);
    }
}

/// Whether every match starts (or ends, with `last`) with a space, past anchors and into a group that must match.
fn space_at_edge(run: &[Item], last: bool) -> bool {
    let mut items = run.iter().filter(|item| !matches!(item.piece, Piece::Anchor));
    let edge = if last { items.next_back() } else { items.next() };
    edge.is_some_and(|item| match item.required() {
        Some(inner) => space_at_edge(inner, last),
        None => item.writes(&[' ']),
    })
}

/// Why a regex block rule surely never matches, or None. The words of a command hold no empty word, no tab and no line
/// break, and are joined by single spaces, so a pattern whose every match must write one of these cannot match.
fn never_matches(source: &str) -> Option<&'static str> {
    let (alternatives, _) = alternatives(source);
    let [run] = alternatives.as_slice() else {
        return None;
    };
    let mut runs = Vec::new();
    required_runs(run, &mut runs);
    let writes = |chars: &[char]| runs.iter().any(|run| run.iter().any(|item| item.writes(chars)));
    let space = |item: &Item| item.writes(&[' ']);
    let twice = |run: &&[Item]| {
        run.iter().any(|item| space(item) && item.least >= 2)
            || run.iter().zip(run.iter().skip(1)).any(|(a, b)| space(a) && space(b))
    };
    if space_at_edge(run, false) {
        Some("this pattern starts with a space, which never matches: the words of a command never start with a space")
    } else if space_at_edge(run, true) {
        Some("this pattern ends with a space, which never matches: the words of a command never end with a space")
    } else if runs.iter().any(twice) {
        Some(
            "this pattern writes two spaces in a row, which never match: the words of a command are joined by single spaces",
        )
    } else if writes(&['\t']) {
        Some(
            "this pattern writes a tab, which never matches: the words of a command hold no tab and are joined by single spaces",
        )
    } else if writes(&['\n', '\r']) {
        Some("this pattern writes a line break, which never matches: the words of a command hold no line break")
    } else {
        None
    }
}

/// The warning of one block rule that never matches.
fn block_warning(rule: &str, i: usize) -> Option<String> {
    if !is_regex_rule(rule) {
        return holds_control(rule).then(|| {
            format!(
                "block[{i}]: this rule never blocks anything: it holds a control character, and a command with a control character is refused"
            )
        });
    }
    // `block_refusal` refuses a command that is too long for every regex rule, so even such a pattern blocks it.
    never_matches(regex_source(rule)).map(|why| {
        format!(
            "block[{i}]: {why} (a command whose words joined are over {MAX_REGEX_INPUT} characters is blocked by every regex rule anyway)"
        )
    })
}

/// The warnings of start and check: the block rules by their place, the allow rules, then the allow rules that a block
/// rule makes dead.
pub fn rule_warnings(allow: &Allow, rules_of_block: &[String], jumped_only: bool) -> Vec<String> {
    let index = |warning: &str| -> Option<usize> { warning.strip_prefix("block[")?.split(']').next()?.parse().ok() };
    let (slow, dead): (Vec<String>, Vec<String>) = block::block_warnings(allow, rules_of_block)
        .into_iter()
        .partition(|warning| warning.starts_with("block["));
    let never = rules_of_block
        .iter()
        .enumerate()
        .filter_map(|(i, rule)| block_warning(rule, i));
    let mut warnings: Vec<String> = slow.into_iter().chain(never).collect();
    warnings.sort_by_key(|warning| index(warning));
    let Allow::Rules(rules) = allow else {
        return warnings;
    };
    warnings.extend(allow_warnings(allow));
    let own = rules.iter().enumerate();
    warnings.extend(own.filter_map(|(i, rule)| allow_warning(rule, i, jumped_only)));
    warnings.extend(dead);
    warnings
}
