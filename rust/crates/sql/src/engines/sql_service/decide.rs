//! The rules of a SQL kind: the inventory check of its lists, the decision on the words of a statement, and the warnings.
//! sqlite uses them too.

use crate::engines::sql::{
    Dialect, Finding, Held, called_function, held_start, judge_findings, match_statement_rule, named_statement_words,
    plain_name, rule_statement, split_rule, sql_block_rule_warnings, statement_tokens,
};
use ksp_base::allowlist::{self, Allow, AllowError, Decision, Refusal, Refused};
use ksp_base::checks::{Checked, InventoryError, check_allow, check_block};
use ksp_base::{Object, block, js};
use serde_json::Value;
use std::cell::RefCell;

/// First words that change data, the schema or the server's statistics, in postgres or in mysql; refused on a read-only
/// target before the rules.
const WRITE_WORDS: [&str; 33] = [
    "insert",
    "update",
    "delete",
    "merge",
    "truncate",
    "create",
    "alter",
    "drop",
    "grant",
    "revoke",
    "comment",
    "refresh",
    "reindex",
    "cluster",
    "call",
    "replace",
    "rename",
    "vacuum",
    "analyze",
    "reassign",
    "security",
    "optimize",
    "repair",
    "checksum",
    "cache",
    "load",
    "restore",
    "deny",
    "batch",
    "recover",
    "split",
    "distribute",
    "revert",
];
/// What a rule for a statement that a read-only target refuses needs.
pub const READ_ONLY_NEEDS: &str = "set \"readOnly\": false on the target";
/// A statement that starts with one of these can hold a statement that writes.
const WRAPPERS: [&str; 7] = ["with", "explain", "desc", "describe", "trace", "vexplain", "copy"];
/// REPLACE writes without INTO in mysql; followed by "(" it is the function. EXPLAIN ANALYZE runs CREATE TABLE AS.
const NESTED_WRITES: [&str; 6] = ["insert", "update", "delete", "merge", "replace", "create"];
/// TRACE of TiDB and VEXPLAIN of Vitess run the statement they hold, after their own options.
const RUNNERS: [&str; 2] = ["trace", "vexplain"];
const SEQUENCE_FUNCTIONS: [&str; 2] = ["nextval", "setval"];
const NOT_BETWEEN: [&str; 4] = [",", "(", ")", "from"];
const READ_HEADS: [&str; 5] = ["select", "with", "values", "table", "("];
/// The words that start a statement and are neither read heads nor writes, after the options of a runner.
const OTHER_HEADS: [&str; 6] = ["set", "do", "call", "show", "kill", "admin"];

pub fn check_read_only(value: Option<&Value>, place: &str) -> Checked<bool> {
    match value {
        None => Ok(true),
        Some(value) => value
            .as_bool()
            .ok_or_else(|| InventoryError(format!("{place}: readOnly: must be true or false"))),
    }
}

fn split_each(rules: &[String], place: &str, list: &str, dialect: Dialect) -> Checked<()> {
    for (i, rule) in rules.iter().enumerate() {
        if allowlist::is_regex_rule(rule) {
            continue;
        }
        if let Err(error) = split_rule(rule, dialect) {
            return Err(InventoryError(format!("{place}: {list}[{i}]: {}", error.message)));
        }
    }
    Ok(())
}

/// A list of rules, never "any", each word rule split by the SQL reader.
pub fn check_sql_allow(entry: &Object, place: &str, noun: &str, dialect: Dialect) -> Checked<Vec<String>> {
    if entry.get("allow").is_some_and(|allow| allow == "any") {
        return Err(InventoryError(format!(
            "{place}: allow: \"any\" is not supported for {noun}s; list the statements"
        )));
    }
    let Allow::Rules(rules) = check_allow(entry, place, false, false)? else {
        return Ok(Vec::new());
    };
    split_each(&rules, place, "allow", dialect)?;
    Ok(rules)
}

/// `check_block`, then each word rule split by the SQL reader, so that a rule the reader refuses is an inventory error
/// and never a rule that matches nothing.
pub fn check_sql_block(entry: &Object, place: &str, dialect: Dialect) -> Checked<Vec<String>> {
    let rules = check_block(entry, place)?;
    split_each(&rules, place, "block", dialect)?;
    Ok(rules)
}

/// Keeps the first error of a rule that the reader refuses, where the JavaScript throws.
fn kept<T: Default>(first: &RefCell<Option<AllowError>>, result: Result<T, AllowError>) -> T {
    result.unwrap_or_else(|error| {
        first.borrow_mut().get_or_insert(error);
        T::default()
    })
}

/// A refusal with the text of what the JavaScript would throw.
pub(super) fn thrown(reason: String, short: String) -> Decision {
    Decision::Refused(Refused {
        reason,
        short,
        unmatched: false,
        blocked: false,
        needs: None,
        trace: None,
    })
}

/// The refusal of the first block rule of the target that matches the words of a statement, or None. A target of a
/// session file can have been edited: a block list that cannot be read refuses.
pub fn blocked_statement(words: &[String], target: &Object, dialect: Dialect) -> Option<Decision> {
    let rules = match block::read_block(target.get("block")) {
        Ok(rules) => rules,
        Err(error) => return Some(thrown(error.clone(), error)),
    };
    let broken = RefCell::new(None);
    let found = block::block_refusal_with(
        words,
        &rules,
        |args, rule| kept(&broken, match_statement_rule(args, rule, dialect)),
        |args, rule| kept(&broken, named_statement_words(args, rule, dialect, 0)),
    );
    match broken.into_inner() {
        Some(error) => Some(thrown(error.message, error.short)),
        None => found,
    }
}

fn block_of(target: &Object) -> Option<Vec<String>> {
    let list = target.get("block")?.as_array()?;
    Some(list.iter().filter_map(Value::as_str).map(str::to_owned).collect())
}

fn allow_of(target: &Object) -> Result<Allow, String> {
    Allow::read(target.get("allow").unwrap_or(&Value::Null))
}

/// The warnings of the block list of a target.
pub fn block_rule_warnings(target: &Object, dialect: Dialect) -> Vec<String> {
    let Some(rules) = block_of(target) else {
        return Vec::new();
    };
    let mut warnings = sql_block_rule_warnings(&rules, dialect).unwrap_or_default();
    let allow = allow_of(target).unwrap_or(Allow::Rules(Vec::new()));
    warnings.extend(block::block_warnings_with(&allow, &rules, |rule| {
        statement_tokens(rule, dialect).ok().flatten()
    }));
    warnings
}

/// The line of the agent notes for a block list that is not empty, or none.
pub fn blocked_line(target: &Object) -> Option<String> {
    let list = target.get("block")?.as_array().filter(|list| !list.is_empty())?;
    // As `join` of JavaScript writes the items of a list that was edited.
    let item = |value: &Value| {
        if value.is_null() {
            String::new()
        } else {
            js::to_text(value)
        }
    };
    let rules: Vec<String> = list.iter().map(item).collect();
    Some(format!(
        "- Blocked statements: {} (refused whatever is allowed, and never sent to a reviewer)",
        block::describe_block(&rules)
    ))
}

/// Whether a read-only target refuses the words: a first word that writes, into followed by a name, a runner whose
/// statement does not start as a read, or a wrapper that holds a write.
pub fn writes_data(words: &[String]) -> bool {
    let first = words.first().map(String::as_str).unwrap_or_default();
    if WRITE_WORDS.contains(&first) {
        return true;
    }
    let next = |i: usize| words.get(i + 1).map(String::as_str);
    if words
        .iter()
        .enumerate()
        .any(|(i, word)| word == "into" && next(i) != Some("@"))
    {
        return true;
    }
    if RUNNERS.contains(&first) {
        let is_head = |word: &str| {
            READ_HEADS.contains(&word)
                || OTHER_HEADS.contains(&word)
                || NESTED_WRITES.contains(&word)
                || WRITE_WORDS.contains(&word)
        };
        let head = words.iter().skip(1).map(String::as_str).find(|word| is_head(word));
        if !head.is_some_and(|head| READ_HEADS.contains(&head)) {
            return true;
        }
    }
    WRAPPERS.contains(&first)
        && words
            .iter()
            .enumerate()
            .any(|(i, word)| NESTED_WRITES.contains(&word.as_str()) && !(word == "replace" && next(i) == Some("(")))
}

/// What takes or sets a value of a sequence, which writes: a call of nextval or setval; in mysql also NEXT VALUE FOR or
/// FROM, NEXT n VALUES, and .nextval after a name. The word that the refusal names, or None.
fn sequence_word(words: &[String], dialect: Dialect) -> Option<String> {
    let called = called_function(words, &SEQUENCE_FUNCTIONS, &[]);
    if called.is_some() || dialect != Dialect::Mysql {
        return called;
    }
    let get = |i: usize| words.get(i).map(String::as_str);
    for (i, word) in words.iter().enumerate() {
        if word == "next" {
            if get(i + 1) == Some("value") && matches!(get(i + 2), Some("for" | "from")) {
                return Some(word.clone());
            }
            let values = words.iter().skip(i + 2).take(3).position(|w| w == "values");
            if let Some(end) = values
                && !words
                    .iter()
                    .skip(i + 1)
                    .take(end + 1)
                    .any(|w| NOT_BETWEEN.contains(&w.as_str()))
            {
                return Some(word.clone());
            }
        }
        if i > 0 && get(i - 1) == Some(".") && plain_name(word) == "nextval" {
            return Some("nextval".to_owned());
        }
    }
    None
}

/// The word of a statement that writes, for a read-only target of postgres or mysql, or None. SET STATEMENT ... FOR
/// writes when the settings before FOR take a value of a sequence, or the statement after FOR writes. One whose FOR
/// cannot be found for certain gives set when a word follows a FOR.
pub(super) fn first_writing(words: &[String], dialect: Dialect) -> Option<String> {
    match held_start(words) {
        Held::Not if writes_data(words) => words.first().cloned(),
        Held::Not => sequence_word(words, dialect),
        Held::At(held) => {
            let (before, after) = words.split_at_checked(held)?;
            sequence_word(before, dialect).or_else(|| first_writing(after, dialect))
        }
        Held::Unsure => {
            let followed = words.iter().rev().skip(1).any(|word| word == "for");
            words.first().filter(|_| followed).cloned()
        }
    }
}

/// The decision on a statement and the findings that the way which allowed it passed.
pub struct Judgement {
    pub decision: Decision,
    pub passed: Vec<Finding>,
}

/// Whether the finding with this reason tests a word that the statement does not have.
fn stands_past(found: &[Finding], reason: &str, words: usize) -> bool {
    let past = |at: &i64| usize::try_from(*at).is_ok_and(|at| at >= words);
    found
        .iter()
        .any(|finding| finding.reason == reason && finding.at.iter().any(past))
}

/// The decision of a SQL kind on the words of a statement, after its reader: for each rule that matches, and for each way
/// of matching it, the findings of the kind's fixed lists that the way does not pass, then read-only, where `writing`
/// gives the word that writes. A way that names every word a finding tests passes it.
pub fn decide_statement(
    words: &[String],
    target: &Object,
    found: &[Finding],
    writing: impl Fn(&[String]) -> Option<String>,
    dialect: Dialect,
) -> Judgement {
    let allow = match allow_of(target) {
        Ok(allow) => allow,
        Err(error) => {
            return Judgement {
                decision: thrown(error.clone(), error),
                passed: Vec::new(),
            };
        }
    };
    let passed = RefCell::new(Vec::new());
    let broken = RefCell::new(None);
    let read_only = target.get("readOnly") != Some(&Value::Bool(false));
    let check = |_: &[String], named: &[bool], _: Option<&str>| {
        let judged = judge_findings(found, named);
        *passed.borrow_mut() = judged.passed;
        if judged.refusal.is_some() {
            return judged.refusal;
        }
        let word = read_only.then(|| writing(words)).flatten()?;
        Some(
            Refusal::new(
                format!("\"{word}\" can change data or the schema, and this target is read-only"),
                "read-only target",
            )
            .needs(READ_ONLY_NEEDS),
        )
    };
    let decision = allowlist::decide_named_with(words, &allow, check, |args, rule, way| {
        kept(&broken, named_statement_words(args, rule, dialect, way))
    });
    let decision = match broken.into_inner() {
        Some(error) => thrown(error.message, error.short),
        None => decision,
    };
    let decision = match &decision {
        // The JavaScript throws while it marks a refusal that stands on a word after the last one.
        Decision::Refused(refused) if refused.trace.is_some() && stands_past(found, &refused.reason, words.len()) => {
            let text = "Cannot read properties of undefined (reading 'length')".to_owned();
            thrown(text.clone(), text)
        }
        _ => decision,
    };
    let passed = if decision.is_allowed() {
        passed.into_inner()
    } else {
        Vec::new()
    };
    Judgement { decision, passed }
}

/// The warnings of the word rules of a target that its fields stop: the simplest statement of each rule, decided by that
/// rule alone, refused with needs.
pub fn statement_field_warnings(
    target: &Object,
    findings: impl Fn(&[String]) -> Vec<Finding>,
    writing: impl Fn(&[String]) -> Option<String>,
    dialect: Dialect,
) -> Vec<String> {
    let Ok(allow) = allow_of(target) else {
        return Vec::new();
    };
    allowlist::field_warnings(&allow, |_, rule, _| {
        let words = rule_statement(&split_rule(rule, dialect).unwrap_or_default());
        let mut alone = target.clone();
        alone.insert("allow".to_owned(), vec![rule].into());
        decide_statement(&words, &alone, &findings(&words), &writing, dialect).decision
    })
}
