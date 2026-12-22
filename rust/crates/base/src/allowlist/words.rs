//! Rules as text, word rules against words, and the words of a command.

use super::engine::{MOST_GROUPS, compile_rule};
use super::marks::with_at;
use crate::js;
use std::fmt;

const REGEX_OPEN: &str = "regex(";
const LITERAL_STAR: &str = "\\*";
/// The most bytes of a command.
const MAX_BYTES: usize = 4096;

/// A refusal of a reader. `at`, when given, is the place in the text, in UTF-16 units, of the character it refuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowError {
    pub message: String,
    pub short: String,
    pub at: Option<usize>,
}

impl AllowError {
    pub fn new(message: impl Into<String>, short: impl Into<String>) -> AllowError {
        AllowError {
            message: message.into(),
            short: short.into(),
            at: None,
        }
    }

    pub fn at(self, at: usize) -> AllowError {
        AllowError { at: Some(at), ..self }
    }
}

impl fmt::Display for AllowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AllowError {}

/// A refusal of a check. `needs` says what the owner can set so that the call is allowed. `at` holds the indexes of the
/// words it refuses and `character` the place of the refused character in the first of them, only while decisions are
/// marked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refusal {
    pub reason: String,
    pub short: String,
    pub needs: Option<String>,
    pub at: Option<Vec<usize>>,
    pub character: Option<usize>,
}

impl Refusal {
    pub fn new(reason: impl Into<String>, short: impl Into<String>) -> Refusal {
        Refusal {
            reason: reason.into(),
            short: short.into(),
            ..Refusal::default()
        }
    }

    pub fn needs(self, needs: impl Into<String>) -> Refusal {
        Refusal {
            needs: Some(needs.into()),
            ..self
        }
    }
}

/// The words of a rule, split at white space.
pub fn rule_tokens(rule: &str) -> Vec<String> {
    let words = js::split_space(rule).into_iter().filter(|word| !word.is_empty());
    words.map(str::to_owned).collect()
}

pub fn is_regex_rule(rule: &str) -> bool {
    let trimmed = js::trim(rule);
    trimmed.starts_with(REGEX_OPEN) && trimmed.ends_with(')')
}

/// The pattern of a regex rule.
pub fn regex_source(rule: &str) -> &str {
    let trimmed = js::trim(rule);
    let inside = trimmed.strip_prefix(REGEX_OPEN).and_then(|rest| rest.strip_suffix(')'));
    inside.unwrap_or_default()
}

/// Whether the text can be a rule, else why not.
pub fn validate_rule(rule: &str) -> Result<(), String> {
    let trimmed = js::trim(rule);
    let open = if trimmed.starts_with(REGEX_OPEN) {
        !trimmed.ends_with(')')
    } else {
        trimmed.contains(REGEX_OPEN)
    };
    if open {
        return Err("regex(...) must be the whole rule".to_owned());
    }
    if is_regex_rule(trimmed) {
        let source = regex_source(trimmed);
        if js::trim(source).is_empty() {
            return Err("regex pattern is empty".to_owned());
        }
        return match compile_rule(source, MOST_GROUPS) {
            Ok(_) => Ok(()),
            Err(mistake) => Err(format!("regex does not compile: {mistake}")),
        };
    }
    let tokens = rule_tokens(rule);
    match tokens.iter().position(|token| token == "...") {
        _ if tokens.is_empty() => Err("rule is empty".to_owned()),
        Some(rest) if rest + 1 != tokens.len() => Err(format!("\"...\" is only allowed as the last token: {rule}")),
        _ => Ok(()),
    }
}

/// What a word rule matched: the arguments of its stars and of its `...`, and the indexes of the arguments that a literal
/// word, or `\*`, matched.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WordMatch {
    pub star: Vec<String>,
    pub rest: Vec<String>,
    pub literal: Vec<usize>,
}

/// A word rule already split into its words, for a kind that splits its rules its own way (SQL).
pub fn match_words(args: &[String], tokens: &[String]) -> Option<WordMatch> {
    let (fixed, open) = match tokens.split_last() {
        Some((last, fixed)) if last == "..." => (fixed, true),
        _ => (tokens, false),
    };
    if args.len() < fixed.len() || (!open && args.len() != fixed.len()) {
        return None;
    }
    let mut found = WordMatch::default();
    for (i, (token, arg)) in fixed.iter().zip(args).enumerate() {
        if token == "*" {
            if arg.starts_with('-') {
                return None;
            }
            found.star.push(arg.clone());
        } else if arg == token && token != LITERAL_STAR || token == LITERAL_STAR && arg == "*" {
            found.literal.push(i);
        } else {
            return None;
        }
    }
    found.rest = args.iter().skip(fixed.len()).cloned().collect();
    Some(found)
}

/// A word rule as the simplest command it allows: literals as written, `\*` as `*`, each `*` as `sample`, `...` left
/// out. None for a regex rule.
pub fn rule_sample(rule: &str, sample: &str) -> Option<Vec<String>> {
    if is_regex_rule(rule) {
        return None;
    }
    let tokens = rule_tokens(rule).into_iter().filter(|token| token != "...");
    let words = tokens.map(|token| match token.as_str() {
        LITERAL_STAR => "*".to_owned(),
        "*" => sample.to_owned(),
        _ => token,
    });
    Some(words.collect())
}

/// A character of a plain word: of a jump, of an ssh command on a target with rules, of an ssh setting in "options".
fn is_plain(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c)
}

/// Whether the word is not empty and holds plain characters only.
pub fn is_safe_token(word: &str) -> bool {
    !word.is_empty() && word.chars().all(is_plain)
}

/// The control characters of a command: C0 but tab, DEL and C1.
fn is_control(c: char) -> bool {
    c != '\t' && c.is_control()
}

/// The place of the first character that passes the test, in UTF-16 units, and the character.
fn first_place(text: &str, test: impl Fn(char) -> bool) -> Option<(usize, char)> {
    let mut at = 0;
    for c in text.chars() {
        if test(c) {
            return Some((at, c));
        }
        at += c.len_utf16();
    }
    None
}

fn describe_char(c: char) -> String {
    if (' '..='~').contains(&c) {
        format!("\"{c}\"")
    } else {
        format!("U+{:04X}", u32::from(c))
    }
}

/// The refusal of a character that is not plain.
fn character_refusal(shown: &str) -> Refusal {
    Refusal::new(
        format!(
            "character {shown} is not allowed: this target only accepts plain commands made of letters, digits and _ @ % \
             + = : , . / - (no quotes, pipes, redirects or shell syntax)"
        ),
        format!("character {shown} not allowed"),
    )
}

fn starts_with_dash() -> (&'static str, &'static str) {
    ("command may not start with \"-\"", "starts with \"-\"")
}

fn too_long(command: &str) -> Result<(), AllowError> {
    if command.len() > MAX_BYTES {
        let message = format!("command is longer than {MAX_BYTES} bytes");
        return Err(AllowError::new(message, "command too long"));
    }
    Ok(())
}

/// The refusal of a command that is no text.
pub fn not_text() -> AllowError {
    AllowError::new("command must be a string", "invalid command")
}

/// The words of a command of at most MAX_BYTES bytes, split on runs of spaces and tabs, not empty.
fn command_words(command: &str) -> Result<Vec<String>, AllowError> {
    too_long(command)?;
    let words: Vec<String> = command
        .split([' ', '\t'])
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    if words.is_empty() {
        return Err(AllowError::new("command is empty", "empty command"));
    }
    Ok(words)
}

/// The words of a command that holds plain words only and does not start with `-`.
pub fn tokenize_ssh_command(command: &str) -> Result<Vec<String>, AllowError> {
    let words = command_words(command)?;
    match plain_words_refusal(&words, &[]) {
        None => Ok(words),
        Some(refusal) => Err(AllowError::new(refusal.reason, refusal.short)),
    }
}

/// The words of a command as `tokenize_ssh_command` cuts them, with a control character refused anywhere, and without its
/// checks of plain words: `plain_words_refusal` makes those for the words that no rule names.
pub fn split_command(command: &str) -> Result<Vec<String>, AllowError> {
    let words = command_words(command)?;
    if let Some((at, c)) = first_place(command, is_control) {
        let refusal = character_refusal(&describe_char(c));
        return Err(AllowError::new(refusal.reason, refusal.short).at(at));
    }
    Ok(words)
}

/// The checks of `tokenize_ssh_command` after the split, in its order, for the words that are not named: each word made
/// only of plain characters, then a first word that does not start with `-`. None when they pass.
pub fn plain_words_refusal(words: &[String], named: &[bool]) -> Option<Refusal> {
    let is_named = |i: usize| named.get(i).copied().unwrap_or(false);
    for (i, word) in words.iter().enumerate() {
        if is_named(i) || is_safe_token(word) {
            continue;
        }
        // An empty word has no such character. No reader gives one; it is refused all the same.
        let (at, shown) =
            first_place(word, |c| !is_plain(c)).map_or((0, "\"\"".to_owned()), |(at, c)| (at, describe_char(c)));
        return Some(with_at(character_refusal(&shown), vec![i], Some(at)));
    }
    if !is_named(0) && words.first().is_some_and(|word| word.starts_with('-')) {
        let (reason, short) = starts_with_dash();
        return Some(with_at(Refusal::new(reason, short), vec![0], Some(0)));
    }
    None
}

/// Checks a command that goes to a shell as it is: not too long, not empty, no control character, no `-` at its start.
pub fn check_raw_ssh_command(command: &str) -> Result<(), AllowError> {
    too_long(command)?;
    if js::trim(command).is_empty() {
        return Err(AllowError::new("command is empty", "empty command"));
    }
    if let Some((at, _)) = first_place(command, |c| c == '\0') {
        return Err(AllowError::new("command contains a NUL byte", "control character").at(at));
    }
    if let Some((at, _)) = first_place(command, is_control) {
        return Err(AllowError::new("command contains a control character", "control character").at(at));
    }
    let start = js::trim_start(command);
    if start.starts_with('-') {
        let (reason, short) = starts_with_dash();
        return Err(AllowError::new(reason, short).at(js::len(command) - js::len(start)));
    }
    Ok(())
}
