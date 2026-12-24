//! A rule of the allow or block list against the words of a statement, and the warnings of the lists.

use super::patterns::{pattern_capitals, pattern_number_name, wide_pattern};
use super::reader::{small_hex, split_rule, units, uuid_end};
use super::sqlite_names::sqlite_name_at;
use super::{
    CAPITALS_WARNING, Dialect, LITERAL_STAR, MODULE_HOLE_WARNING, NAME_HOLE_WARNING, NUMBER_NAME_WARNING, REST,
    SQLITE_RULE_NAME_WARNING, STAR_WARNING, WIDE_WARNING,
};
use ksp_base::allowlist::{self, AllowError, Refusal, is_regex_rule, match_named, regex_source, rule_warning};

/// The words after which only a name can stand.
const NAME_PLACES: [&str; 6] = ["from", "join", "into", "update", "table", "describe"];
/// What a * of a rule is in the test of cover: one value, which no word of the reader is.
const VALUE_TOKEN: &str = "* value";

fn get(words: &[String], at: usize) -> Option<&str> {
    words.get(at).map(String::as_str)
}

fn digits(word: Option<&str>) -> bool {
    word.is_some_and(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether a sign at `words[at]` may start a number: at the start, or after a punctuation mark that is not a closing
/// bracket. After a name, a value, a string or a closing bracket it is the operator.
fn sign_starts(words: &[String], at: usize) -> bool {
    let Some(before) = at.checked_sub(1).and_then(|at| get(words, at)) else {
        return true;
    };
    let mut chars = before.chars();
    let mark = chars.next().filter(|_| chars.next().is_none());
    mark.is_some_and(|c| "(,.=<>+-*/%!|&^~:;[{?@#".contains(c))
}

/// The length of a uuid.
const UUID: usize = 36;

fn is_uuid(word: &str) -> bool {
    word.len() == UUID && uuid_end(&units(word), 0, small_hex) == Some(UUID)
}

fn is_blob(word: &str) -> bool {
    word.strip_prefix("0x").is_some_and(|rest| rest.chars().all(small_hex))
}

/// How many words of the statement one value takes from `at`: a single-quoted string, a sqlite blob x'..', a text of cql
/// in $$, a uuid, an N'..' of tsql and oracle or, in cql, a blob 0x.. is 1 (no other dialect gives such a word); a number is an optional sign, digits, and an optional "." with digits. 0 when no value starts there.
pub fn value_length(words: &[String], at: usize, dialect: Dialect) -> usize {
    let Some(word) = get(words, at) else { return 0 };
    if ["'", "x'", "n'", "$$"].iter().any(|mark| word.starts_with(mark)) || is_uuid(word) {
        return 1;
    }
    if dialect == Dialect::Cql && is_blob(word) {
        return 1;
    }
    let mut next = at;
    if word == "-" || word == "+" {
        if !sign_starts(words, at) {
            return 0;
        }
        next += 1;
    }
    if !digits(get(words, next)) {
        return 0;
    }
    next += 1;
    if get(words, next) == Some(".") && digits(get(words, next + 1)) {
        next += 2;
    }
    next - at
}

/// A word rule against the words of a statement: each * takes one value, \* the SQL star, any other rule word that
/// word; ... at the end takes the rest. None when the rule does not match, else for each word whether a rule word other
/// than * and ... took it: such a word is named by the rule.
pub fn match_sql_words(words: &[String], rule_words: &[String], dialect: Dialect) -> Option<Vec<bool>> {
    let open = rule_words.last().is_some_and(|w| w == REST);
    let fixed = rule_words.len() - usize::from(open);
    let mut named = vec![false; words.len()];
    let mut at = 0;
    for rule_word in rule_words.iter().take(fixed) {
        if rule_word == "*" {
            match value_length(words, at, dialect) {
                0 => return None,
                size => at += size,
            }
        } else {
            let wanted = if rule_word == LITERAL_STAR { "*" } else { rule_word };
            if get(words, at) != Some(wanted) {
                return None;
            }
            *named.get_mut(at)? = true;
            at += 1;
        }
    }
    (open || at == words.len()).then_some(named)
}

/// One rule against the words of a statement, by way number `way` of matching it: None when it does not match or has no
/// such way, else for each word whether that way names it. A regex rule is tried on the words joined by single spaces; a
/// word rule has only way 0.
pub fn named_statement_words(
    words: &[String],
    rule: &str,
    dialect: Dialect,
    way: usize,
) -> Result<Option<Vec<bool>>, AllowError> {
    if is_regex_rule(rule) {
        return Ok(match_named(words, rule, way));
    }
    if way != 0 {
        return Ok(None);
    }
    Ok(match_sql_words(words, &split_rule(rule, dialect)?, dialect))
}

/// The plain matcher of a block rule, which names nothing; `block_refusal` never gives it a regex rule.
pub fn match_statement_rule(words: &[String], rule: &str, dialect: Dialect) -> Result<bool, AllowError> {
    Ok(match_sql_words(words, &split_rule(rule, dialect)?, dialect).is_some())
}

/// The words of a word rule for the test of cover, with each * as one value; None for a regex rule.
pub fn statement_tokens(rule: &str, dialect: Dialect) -> Result<Option<Vec<String>>, AllowError> {
    if is_regex_rule(rule) {
        return Ok(None);
    }
    let words = split_rule(rule, dialect)?.into_iter();
    Ok(Some(
        words
            .map(|w| if w == "*" { VALUE_TOKEN.to_owned() } else { w })
            .collect(),
    ))
}

/// A check of a fixed list of a SQL kind that a statement fails: `at` holds the indexes of the words that it tests, and
/// it is passed when the rule names every one of them. -1 stands for no word, which no rule names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub at: Vec<i64>,
    pub reason: String,
    pub short: String,
    /// The client reads a file of this machine (LOAD DATA LOCAL INFILE of mysql).
    pub local_file: bool,
}

/// The first refusal that the rule does not pass, and the findings it passed.
pub struct Judged {
    pub refusal: Option<Refusal>,
    pub passed: Vec<Finding>,
}

pub fn judge_findings(findings: &[Finding], named: &[bool]) -> Judged {
    let index = |at: &i64| usize::try_from(*at).unwrap_or(usize::MAX);
    let mut passed = Vec::new();
    for finding in findings {
        if !finding.at.iter().all(|at| named.get(index(at)) == Some(&true)) {
            let refusal = Refusal::new(finding.reason.clone(), finding.short.clone());
            let at = finding.at.iter().map(index).collect();
            return Judged {
                refusal: Some(allowlist::with_at(refusal, at, None)),
                passed,
            };
        }
        passed.push(finding.clone());
    }
    Judged { refusal: None, passed }
}

/// A bare * rule word right after select or "(" is almost always meant as \*.
pub fn star_warning(rule_words: &[String]) -> bool {
    rule_words
        .windows(2)
        .any(|pair| matches!(pair, [before, word] if word == "*" && (before == "select" || before == "(")))
}

/// Whether a * hole stands right after a word of NAME_PLACES.
pub fn name_hole(rule_words: &[String]) -> bool {
    rule_words
        .windows(2)
        .any(|pair| matches!(pair, [before, word] if word == "*" && NAME_PLACES.contains(&before.as_str())))
}

/// Whether a * hole stands after USING NAME "(", in the arguments of a sqlite virtual table.
pub fn module_hole(rule_words: &[String]) -> bool {
    let at = rule_words
        .iter()
        .enumerate()
        .position(|(i, word)| word == "using" && get(rule_words, i + 2) == Some("("));
    at.is_some_and(|at| rule_words.iter().skip(at + 3).any(|w| w == "*"))
}

/// The words of a rule as a statement: a hole is a value (0), the SQL star "*", the rest nothing.
pub fn rule_statement(rule_words: &[String]) -> Vec<String> {
    let words = rule_words.iter().filter(|w| *w != REST);
    words
        .map(|word| match word.as_str() {
            "*" => "0".to_owned(),
            LITERAL_STAR => "*".to_owned(),
            _ => word.clone(),
        })
        .collect()
}

fn word_rule_warnings(rule: &str, dialect: Dialect) -> Result<Vec<&'static str>, AllowError> {
    let words = split_rule(rule, dialect)?;
    let sqlite = dialect == Dialect::Sqlite;
    let found = [
        (star_warning(&words), STAR_WARNING),
        (name_hole(&words), NAME_HOLE_WARNING),
        (sqlite && module_hole(&words), MODULE_HOLE_WARNING),
        (
            sqlite && sqlite_name_at(&rule_statement(&words)).is_some(),
            SQLITE_RULE_NAME_WARNING,
        ),
    ];
    Ok(found.iter().filter(|(on, _)| *on).map(|(_, text)| *text).collect())
}

fn sql_rule_warning(rule: &str, dialect: Dialect) -> Result<Vec<&'static str>, AllowError> {
    if !is_regex_rule(rule) {
        return word_rule_warnings(rule, dialect);
    }
    let wide = wide_pattern(regex_source(rule)).then_some(WIDE_WARNING);
    Ok(rule_warning(rule).into_iter().chain(wide).collect())
}

fn listed(
    name: &str,
    rules: &[String],
    warnings_of: impl Fn(&str) -> Result<Vec<&'static str>, AllowError>,
) -> Result<Vec<String>, AllowError> {
    let mut all = Vec::new();
    for (i, rule) in rules.iter().enumerate() {
        let warnings = warnings_of(rule)?.into_iter();
        all.extend(warnings.map(|warning| format!("{name}[{i}]: {warning}")));
    }
    Ok(all)
}

/// The warnings of an allow list of a SQL kind, by index.
pub fn sql_rule_warnings(allow: &[String], dialect: Dialect) -> Result<Vec<String>, AllowError> {
    listed("allow", allow, |rule| sql_rule_warning(rule, dialect))
}

/// The warnings of a block list, by index, for rules that block less than they seem to or nothing.
pub fn sql_block_rule_warnings(block: &[String], dialect: Dialect) -> Result<Vec<String>, AllowError> {
    listed("block", block, |rule| {
        if !is_regex_rule(rule) {
            return word_rule_warnings(rule, dialect);
        }
        let source = regex_source(rule);
        let capitals = pattern_capitals(source, dialect).then_some(CAPITALS_WARNING);
        let number = pattern_number_name(source, dialect).then_some(NUMBER_NAME_WARNING);
        Ok(capitals.into_iter().chain(number).collect())
    })
}
