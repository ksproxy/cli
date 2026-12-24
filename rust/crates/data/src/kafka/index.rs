//! The Kafka kind (src/kinds/kafka/index.js): the command-line clients the user installed, run by ksproxy start through
//! the command engine. The first word picks the program from a fixed table; the server and the client configuration are
//! the user's.

use super::properties::property_secrets;
use crate::command::{PLAIN_WORDS, has_lookaround, match_named_flags};
use ksp_base::allowlist::{
    Allow, AllowError, Decision, Refusal, allow_warnings, decide_named_with, describe_allow, field_warnings,
    is_regex_rule, not_text, plain_words_refusal, reader_trace, regex_source, split_command, trace_when_marking,
};
use ksp_base::block::{block_refusal, block_warnings, describe_block, read_block};
use ksp_base::block_words::{never_blocks_text, rule_words};
use ksp_base::checks::{self, Checked, InventoryError};
use ksp_base::command::{Client, resolve_program, run_client};
use ksp_base::doctor::{DOCTOR_MAX_BYTES, client_verdict, hidden_of, shown};
use ksp_base::refs::is_secret_ref;
use ksp_base::text::clip;
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Checkup, Decided, Detail, ForCheckCtx, Kind, Names, OpenCtx, OpenFailed, Opened,
    Performed, PlaceFile, RecordCtx, Secrets, Tool, ValidateCtx,
};
use ksp_base::trust::read_limited_file;
use ksp_base::{Env, Object, js, shared};
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const KAFKA_KEYS: [&str; 9] = [
    "name",
    "bootstrap",
    "clientConfig",
    "binDir",
    "writes",
    "description",
    "allow",
    "block",
    "review",
];
const PROGRAMS: [(&str, &str); 6] = [
    ("topics", "kafka-topics"),
    ("groups", "kafka-consumer-groups"),
    ("configs", "kafka-configs"),
    ("acls", "kafka-acls"),
    ("log-dirs", "kafka-log-dirs"),
    ("broker-api-versions", "kafka-broker-api-versions"),
];
const FIRST_WORDS: &str = "topics, groups, configs, acls, log-dirs, broker-api-versions";
/// The most of a client file that is read for its password values.
const CLIENT_FILE_MAX_BYTES: u64 = 1024 * 1024;
/// The options of the Kafka clients whose value is a server, a file, a configuration or a property. A start of one of
/// these names, even of one letter, is that option too.
const FIXED_OPTIONS: &[&str] = &[
    "bootstrap-server",
    "bootstrap-controller",
    "broker-list",
    "command-config",
    "config",
    "config-file",
    "zookeeper",
    "zk-tls-config-file",
    "admin.config",
    "consumer.config",
    "producer.config",
    "consumer-property",
    "producer-property",
    "command-property",
    "property",
    "producer-props",
    "authorizer-properties",
    "formatter-config",
    "formatter-property",
    "reader-property",
    "add-config-file",
    "delete-config-file",
    "offsets-file",
    "offset-json-file",
    "from-file",
    "files",
    "reassignment-json-file",
    "topics-to-move-json-file",
    "path-to-json-file",
    "truststore",
    "keystore",
];
const WRITE_FLAGS: &[&str] = &[
    "create",
    "delete",
    "alter",
    "add",
    "remove",
    "add-config",
    "delete-config",
    "reset-offsets",
    "delete-offsets",
    "execute",
    "partitions",
    "replication-factor",
    "replica-assignment",
    "force",
    "delete-records",
    "to-earliest",
    "to-latest",
    "to-offset",
    "to-datetime",
    "to-current",
    "shift-by",
    "by-duration",
];
/// Beside the write flags, names that may hold "config" and the like and set nothing.
const READ_OK: [&str; 5] = ["entity-type", "entity-name", "entity-default", "describe", "all"];
/// The whole options of the six clients whose names are starts of a fixed name, each with the first word of the one
/// client that has it.
const WHOLE_OPTIONS: [(&str, &str); 5] = [
    ("consumer", "acls"),
    ("producer", "acls"),
    ("authorizer", "acls"),
    ("broker", "configs"),
    ("offsets", "groups"),
];
/// Options that Kafka clients share and that never carry a server, a file or a configuration.
const EVERYDAY_OPTIONS: [&str; 11] = [
    "topic",
    "group",
    "partition",
    "partitions",
    "max-messages",
    "from-beginning",
    "timeout-ms",
    "replication-factor",
    "entity-name",
    "entity-type",
    "formatter",
];
const NAME_FLAGS: [&str; 4] = ["--topic", "--group", "--entity-name", "--principal"];
const MIN_ABBREVIATION: usize = 2;
const WRITES_NEEDED: &str = "set \"writes\": true on the target";
const FIRST_WORD_REASON: &str = "the first word of a kafka rule is a client name of small letters, digits and \"-\" that starts with a letter or a digit";
/// The options that ksproxy gives to every client.
const KSPROXY_OPTIONS: [&str; 2] = ["bootstrap-server", "command-config"];
const CLIENT_NOT_PROGRAM: &str =
    "the first word of a kafka command is the client name without \"kafka-\", such as topics";
const NO_RULE: &str = "no rule of this target names it";

static NAMES: Names = Names {
    key: "kafka",
    flag: Some("kafka"),
    label: "kfk",
    word: "kafka",
    noun: "kafka target",
    count_noun: "kafka target(s)",
};

static TOOL: Tool = Tool {
    name: "kafka_exec",
    name_key: "target",
    detail_key: "command",
    detail: Detail::Text,
};

fn is_program_word(word: &str) -> bool {
    PROGRAMS.iter().any(|(first, _)| *first == word)
}

/// The client program of a first word: from the table, else kafka-WORD.
fn client_name(word: &str) -> String {
    let known = PROGRAMS.iter().find(|(first, _)| *first == word);
    known.map_or_else(|| format!("kafka-{word}"), |(_, name)| (*name).to_owned())
}

/// A first word outside the table that a rule may name.
fn is_client_word(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The name of a word that starts with "-": the text after the dashes up to a "=", in lower case.
fn option_name(word: &str) -> Option<String> {
    if !word.starts_with('-') {
        return None;
    }
    let lower = js::lower(word);
    let name = lower.split('=').next().unwrap_or_default();
    Some(name.trim_start_matches('-').to_owned())
}

fn first_word(rule: &str) -> &str {
    rule_words(rule).first().copied().unwrap_or_default()
}

/// The first words outside the table that the word rules name, in rule order, once each.
fn named_first_words(allow: &[String]) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for rule in allow.iter().filter(|rule| !is_regex_rule(rule)) {
        let word = first_word(rule);
        if is_client_word(word) && !is_program_word(word) && !words.iter().any(|w| w == word) {
            words.push(word.to_owned());
        }
    }
    words
}

fn check_bootstrap(value: Option<&Value>, place: &str) -> Checked<String> {
    let host = |host: &str| {
        (1..=253).contains(&host.len())
            && host.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '.')
            && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    };
    let port = |port: &str| {
        (1..=5).contains(&port.len())
            && !port.starts_with('0')
            && port.bytes().all(|b| b.is_ascii_digit())
            && port.parse::<u16>().is_ok()
    };
    let valid = |entry: &str| entry.split_once(':').is_some_and(|(h, p)| host(h) && port(p));
    match value.and_then(Value::as_str).filter(|v| v.split(',').all(valid)) {
        Some(value) => Ok(value.to_owned()),
        None => Err(InventoryError(format!(
            "{place}: bootstrap: must be one or more host:port joined by commas (a host of letters, digits, dots and \"-\" that does not start with \"-\", and a port from 1 to 65535)"
        ))),
    }
}

/// An optional file or folder: absolute or after ~/, expanded and normalised; null when left out.
fn optional_path(value: Option<&Value>, at: &str) -> Checked<Value> {
    let Some(value) = value else {
        return Ok(Value::Null);
    };
    let path = checks::absolute_path(value, at)?;
    Ok(js::path::resolve_in("/", &[&path]).into())
}

fn check_writes(value: Option<&Value>, place: &str) -> Checked<bool> {
    match value {
        None => Ok(false),
        Some(value) => value
            .as_bool()
            .ok_or_else(|| InventoryError(format!("{place}: writes: must be true or false"))),
    }
}

/// A regex rule is matched as on a command target, so a lookaround is refused here too.
fn check_kafka_allow(entry: &Object, place: &str) -> Checked<Vec<String>> {
    if entry.get("allow").and_then(Value::as_str) == Some("any") {
        return Err(InventoryError(format!(
            "{place}: allow: \"any\" is not supported for kafka targets; list the commands"
        )));
    }
    let checked = checks::check_allow(entry, place, false, false)?;
    // "any" is refused above, so the list is one of rules.
    let rules = if let Allow::Rules(rules) = checked {
        rules
    } else {
        Vec::new()
    };
    for (i, rule) in rules.iter().enumerate() {
        if is_regex_rule(rule) && has_lookaround(regex_source(rule)) {
            return Err(InventoryError(format!(
                "{place}: allow[{i}]: a regex rule of a kafka target may not use a lookaround, (?= (?! (?<= or (?<!, because ksproxy could not tell which options the rule allows"
            )));
        }
    }
    Ok(rules)
}

/// The client for a name: the bare name, then the name with .sh, in the folder or on the PATH of ksproxy start.
fn find_client(name: &str, bin_dir: Option<&str>, env: &Env) -> Option<String> {
    [name.to_owned(), format!("{name}.sh")].iter().find_map(|file| {
        let file = bin_dir.map_or_else(|| file.clone(), |dir| js::path::join(&[dir, file]));
        resolve_program(&file, env).ok()
    })
}

fn text_of<'a>(target: &'a Object, key: &str) -> Option<&'a str> {
    target.get(key).and_then(Value::as_str)
}

/// The rules of a list of a target, those that are texts.
fn rules_of(target: &Object, key: &str) -> Vec<String> {
    let list = target.get(key).and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// What the target needs on this machine.
struct Located {
    /// A first word to a path.
    programs: Object,
    missing: Vec<String>,
}

fn locate(target: &Object, env: &Env) -> Result<Located, String> {
    // One from a source is written when the target opens.
    if let Some(file) = text_of(target, "clientConfig")
        && !is_secret_ref(&file.into())
        && !std::fs::metadata(file).is_ok_and(|found| found.is_file())
    {
        return Err(format!("clientConfig {file} is not a regular file that exists"));
    }
    let bin_dir = text_of(target, "binDir");
    let mut words: Vec<String> = PROGRAMS.iter().map(|(word, _)| (*word).to_owned()).collect();
    words.extend(named_first_words(&rules_of(target, "allow")));
    let mut programs = Object::new();
    let mut missing = Vec::new();
    for word in &words {
        match find_client(&client_name(word), bin_dir, env) {
            Some(found) => {
                programs.insert(word.clone(), found.into());
            }
            None => missing.push(client_name(word)),
        }
    }
    if missing.len() == words.len() {
        let place = bin_dir.map_or_else(|| "on PATH".to_owned(), |dir| format!("in {dir}"));
        return Err(format!("none of the Kafka client programs was found {place}"));
    }
    Ok(Located {
        programs: js::object_order(programs),
        missing,
    })
}

/// An option that changes the server or the client configuration or names a file, a configuration or a property, and a
/// start of a fixed name, even of one letter, which a client takes as an abbreviation.
fn is_fixed_option(word: &str, first: &str) -> bool {
    let Some(name) = option_name(word).filter(|name| !name.is_empty()) else {
        return false;
    };
    let name = name.as_str();
    let file_like = ["file", "config", "propert", "props"]
        .iter()
        .any(|part| name.contains(part));
    let read_ok = READ_OK.contains(&name) || WRITE_FLAGS.contains(&name);
    if FIXED_OPTIONS.iter().any(|fixed| name.starts_with(fixed)) || (file_like && !read_ok) {
        return true;
    }
    let everyday = EVERYDAY_OPTIONS.contains(&name) && !(first == "reassign-partitions" && name == "topic");
    let whole = everyday
        || WHOLE_OPTIONS.contains(&(name, first))
        || (is_program_word(first) && (is_write_flag(word) || read_ok));
    !whole && FIXED_OPTIONS.iter().any(|fixed| fixed.starts_with(name))
}

fn sets_properties(name: &str) -> bool {
    name.contains("propert") || name.contains("props")
}

/// Whether an option of the fixed list may take several values.
fn several_values(word: &str) -> bool {
    let name = option_name(word).unwrap_or_default();
    sets_properties(&name)
        || FIXED_OPTIONS
            .iter()
            .any(|fixed| fixed.starts_with(&name) && sets_properties(fixed))
}

/// A write flag, or an abbreviation of one of at least two characters.
fn is_write_flag(word: &str) -> bool {
    option_name(word).is_some_and(|name| {
        js::len(&name) >= MIN_ABBREVIATION && WRITE_FLAGS.iter().any(|flag| flag.starts_with(&name))
    })
}

/// The option of ksproxy itself that a word gives, in any form.
fn ksproxy_option(word: &str) -> Option<&'static str> {
    let name = option_name(word).filter(|name| !name.is_empty())?;
    KSPROXY_OPTIONS
        .into_iter()
        .find(|option| name.starts_with(option) || option.starts_with(&name))
}

fn looks_like_path(text: &str) -> bool {
    text.contains('/') && (text.starts_with(['/', '~', '.']) || text.split('/').any(|part| part == ".."))
}

/// A word, or the value after its "=", that points at a file on this machine.
fn is_path_word(i: usize, words: &[String]) -> bool {
    let word = words.get(i).map_or("", String::as_str);
    let (flag, value) = word.split_once('=').unwrap_or((word, ""));
    let before = i.checked_sub(1).and_then(|at| words.get(at)).map_or("", String::as_str);
    let named = |flag: &str| NAME_FLAGS.contains(&js::lower(flag).as_str());
    let names = words.first().is_some_and(|w| is_program_word(w)) && (named(flag) || named(before));
    !names && (looks_like_path(word) || looks_like_path(value))
}

fn named_at(named: &[bool], i: usize) -> bool {
    named.get(i) == Some(&true)
}

/// Whether the option of the fixed list at `words[i]` is opened by what one way names: the option and its values.
fn fixed_open(words: &[String], named: &[bool], i: usize) -> bool {
    let word = words.get(i).map_or("", String::as_str);
    let mut end = i + 1;
    if several_values(word) {
        while words.get(end).is_some_and(|w| !w.starts_with('-')) {
            end += 1;
        }
    } else if !word.contains('=') && end < words.len() {
        end += 1;
    }
    (i..end).all(|at| named_at(named, at))
}

fn value_needs(word: &str) -> String {
    if several_values(word) {
        let option = word.split('=').next().unwrap_or_default();
        return format!("write every value of \"{option}\" in the rule");
    }
    format!("write the value of \"{word}\" in the rule")
}

fn needs_if(refusal: Refusal, named: bool, needs: impl Into<String>) -> Refusal {
    if named { refusal.needs(needs) } else { refusal }
}

/// The checks of the words of a call that know what a rule names.
fn words_refusal(writes: bool, words: &[String], named: &[bool]) -> Option<Refusal> {
    if let Some(plain) = plain_words_refusal(words, named) {
        return Some(plain);
    }
    // An option that ksproxy sets is refused for every rule, so it is the reason before any other.
    let given = words
        .iter()
        .enumerate()
        .find_map(|(i, word)| Some((i, ksproxy_option(word)?)));
    if let Some((i, option)) = given {
        let reason = format!("the option --{option} is set by ksproxy for this target and cannot be given");
        let refusal = Refusal::new(reason.clone(), "set by ksproxy");
        return Some(needs_if(refusal, named_at(named, i), reason));
    }
    let first = words.first().map_or("", String::as_str);
    if !is_program_word(first) {
        let shown = clip(first, 64);
        if !named_at(named, 0) {
            let reason =
                format!("unknown kafka command \"{shown}\": the first word is not one of {FIRST_WORDS}: {NO_RULE}");
            return Some(Refusal::new(reason, "unknown kafka command"));
        }
        if !is_client_word(first) {
            let reason = format!(
                "unknown kafka command \"{shown}\": a first word that a rule names must start with a lower case letter or a digit and hold only lower case letters, digits and \"-\""
            );
            return Some(Refusal::new(reason, "unknown kafka command").needs(FIRST_WORD_REASON));
        }
    }
    let free = |test: &dyn Fn(usize, &str) -> bool| {
        let mut each = words.iter().enumerate();
        each.find(|(i, word)| !named_at(named, *i) && test(*i, word))
            .map(|(_, word)| word)
    };
    let fixed = words
        .iter()
        .enumerate()
        .find(|(i, word)| is_fixed_option(word, first) && !fixed_open(words, named, *i));
    if let Some((i, word)) = fixed {
        let reason = format!(
            "\"{word}\" changes the server or the client configuration, or names a file, a configuration or a property: a rule must write the option and its value"
        );
        let refusal = Refusal::new(reason, "fixed option refused");
        return Some(needs_if(refusal, named_at(named, i), value_needs(word)));
    }
    if let Some(word) = free(&|i, _| is_path_word(i, words)) {
        let reason = format!(
            "\"{word}\" looks like a path on this machine, a word with a \"/\" that starts with \"/\", \"~\" or \".\" or holds a \"..\" part: {NO_RULE}"
        );
        return Some(Refusal::new(reason, "path refused"));
    }
    if let Some(word) = free(&|_, word| word.starts_with('@')) {
        let reason = format!("\"{word}\" looks like an argument file, a word that starts with \"@\": {NO_RULE}");
        return Some(Refusal::new(reason, "path refused"));
    }
    // ksproxy does not know what a client outside the table does, so every such client needs writes.
    if !is_program_word(first) {
        if writes {
            return None;
        }
        let reason = format!(
            "the client {} can change the cluster and writes are off for this target",
            client_name(first)
        );
        return Some(Refusal::new(reason, "writes are off").needs(WRITES_NEEDED));
    }
    let write = words.iter().enumerate().find(|(_, word)| is_write_flag(word));
    if let Some((i, word)) = write
        && !writes
    {
        let reason = format!("\"{word}\" is a write flag and writes are off for this target");
        return Some(needs_if(
            Refusal::new(reason, "writes are off"),
            named_at(named, i),
            WRITES_NEEDED,
        ));
    }
    None
}

/// A write flag of a client of the table that the rule does not name where it stands.
fn write_rule_refusal(words: &[String], named: &[bool], rule: Option<&str>) -> Option<Refusal> {
    if !words.first().is_some_and(|w| is_program_word(w)) {
        return None;
    }
    let mut each = words.iter().enumerate();
    let (_, write) = each.find(|(i, word)| !named_at(named, *i) && is_write_flag(word))?;
    Some(match rule {
        None => Refusal::new(
            format!("\"{write}\" needs a rule that names it: a wildcard or a reviewer cannot allow a write"),
            "write needs a rule",
        ),
        Some(_) => Refusal::new(
            format!(
                "\"{write}\" is a write flag that the rule does not name where it stands: write it at that place of the rule"
            ),
            "write not named here",
        ),
    })
}

/// `^(?:[A-Za-z0-9_@%=:,/-]|\\[.+-])+$`: a word that a plain regex rule writes out.
fn is_plain_token(token: &str) -> bool {
    let mut chars = token.chars();
    while let Some(c) = chars.next() {
        let fits = match c {
            '\\' => matches!(chars.next(), Some('.' | '+' | '-')),
            _ => c.is_ascii_alphanumeric() || "_@%=:,/-".contains(c),
        };
        if !fits {
            return false;
        }
    }
    !token.is_empty()
}

const OPEN_TOKEN: &str = "\\S+";

/// The warnings of the regex rules that never allow anything because they name an option of the fixed list and leave its
/// value open: only for a rule of plain words or \S+ whose first word is written out.
fn open_value_warnings(allow: &[String]) -> Vec<String> {
    let warning = |(n, rule): (usize, &String)| {
        if !is_regex_rule(rule) {
            return None;
        }
        let tokens: Vec<&str> = regex_source(rule).split(' ').collect();
        let plain = |token: &&str| *token == OPEN_TOKEN || is_plain_token(token);
        if tokens.first() == Some(&OPEN_TOKEN) || !tokens.iter().all(plain) {
            return None;
        }
        let words: Vec<String> = tokens.iter().map(|token| token.replace('\\', "")).collect();
        let first = words.first()?;
        let option = words.iter().enumerate().skip(1).find(|(i, word)| {
            tokens.get(*i) != Some(&OPEN_TOKEN)
                && tokens.get(i + 1) == Some(&OPEN_TOKEN)
                && !word.contains('=')
                && is_fixed_option(word, first)
                && ksproxy_option(word).is_none()
                && !several_values(word)
        })?;
        Some(format!(
            "allow[{n}]: this rule never allows anything: {}",
            value_needs(option.1)
        ))
    };
    allow.iter().enumerate().filter_map(warning).collect()
}

/// The warning text for a word block rule by its first word.
fn first_word_text(rule: &str) -> Option<String> {
    let first = first_word(rule);
    if is_regex_rule(rule) || first == "*" || first == "..." {
        return None;
    }
    let program = first.starts_with("kafka-");
    if is_client_word(first) {
        return program.then(|| {
            format!(
                "this rule only sees a command that starts with \"{first}\", which would run the client {}: {CLIENT_NOT_PROGRAM}",
                client_name(first)
            )
        });
    }
    let more = if program {
        format!("; {CLIENT_NOT_PROGRAM}")
    } else {
        String::new()
    };
    Some(format!(
        "this rule never blocks a command that runs: its first word \"{first}\" is not a client name (a client name is small letters, digits and \"-\", and starts with a letter or a digit){more}"
    ))
}

/// The warnings of the block rules that never block a command that runs, or that surely never match.
fn never_blocks(block: &[String]) -> Vec<String> {
    let warning = |(i, rule): (usize, &String)| {
        let text = never_blocks_text(rule).or_else(|| first_word_text(rule))?;
        Some(format!("block[{i}]: {text}"))
    };
    block.iter().enumerate().filter_map(warning).collect()
}

/// The index in `block[index]: ...`.
fn index_of(warning: &str) -> usize {
    let inside = warning.split_once('[').map_or("", |(_, rest)| rest);
    let number = inside.split_once(']').map_or("", |(number, _)| number);
    number.parse().unwrap_or(0)
}

/// A call that is refused with the text of an error.
fn thrown(message: String) -> Decided {
    Decided::from(AllowError::new(message.clone(), message))
}

/// The propertySecrets of the client file at `file`: none for one that cannot be read, which the client cannot use
/// either.
fn file_passwords(file: Option<&str>) -> Vec<String> {
    let read = file.and_then(|file| read_limited_file(file, false, CLIENT_FILE_MAX_BYTES).ok());
    read.map_or_else(Vec::new, |bytes| property_secrets(&String::from_utf8_lossy(&bytes)))
}

fn private_paths(opened: &Opened) -> Vec<String> {
    rules_of(&opened.extras, "privatePaths")
}

fn fixed_args(target: &Object) -> Option<Vec<String>> {
    let mut args = vec![
        "--bootstrap-server".to_owned(),
        text_of(target, "bootstrap")?.to_owned(),
    ];
    match target.get("clientConfig")? {
        Value::Null => {}
        Value::String(file) => args.extend(["--command-config".to_owned(), file.clone()]),
        _ => return None,
    }
    Some(args)
}

/// The value of a field as a template string writes it.
fn template(target: &Object, key: &str) -> String {
    target.get(key).map_or_else(|| "undefined".to_owned(), js::to_text)
}

fn writes(target: &Object) -> bool {
    target.get("writes").is_some_and(js::is_truthy)
}

/// The Kafka kind.
#[derive(Debug, Default)]
pub struct KafkaKind {
    /// The clients found at a call, for a first word that only a regex rule names, by the programs and the folder of
    /// the target and by the word; kept once found, until the target opens again.
    late: Arc<Mutex<HashMap<(String, String), String>>>,
}

impl KafkaKind {
    /// What kept clients belong to: the programs and the folder of an opened target.
    fn owner(programs: Option<&Value>, bin_dir: Option<&Value>) -> String {
        js::stringify(&json!([programs, bin_dir]))
    }

    fn late_key(target: &Object, word: &str) -> (String, String) {
        (
            Self::owner(target.get("programs"), target.get("binDir")),
            word.to_owned(),
        )
    }

    fn kept(&self, key: &(String, String)) -> Option<String> {
        self.late.lock().ok()?.get(key).cloned()
    }

    /// The client of a first word, looked for at this call when only a regex rule names it.
    fn late_client(&self, target: &Object, word: &str, env: &Env) -> Option<String> {
        let key = Self::late_key(target, word);
        self.kept(&key).or_else(|| {
            let found = find_client(&client_name(word), text_of(target, "binDir"), env)?;
            if let Ok(mut late) = self.late.lock() {
                late.insert(key, found.clone());
            }
            Some(found)
        })
    }

    /// The client that perform runs for a first word: the one of the target, else the one a call found, else looked up
    /// again.
    fn client_of(&self, target: &Object, word: &str, env: &Env) -> Option<String> {
        let programs = target.get("programs").and_then(Value::as_object);
        match programs.and_then(|p| p.get(word)) {
            Some(program) => program.as_str().map(str::to_owned),
            None => self
                .kept(&Self::late_key(target, word))
                .or_else(|| find_client(&client_name(word), text_of(target, "binDir"), env)),
        }
    }

    /// A first word whose client is missing: none, or the refusal; an error when the target lists no clients.
    fn client_refusal(&self, target: &Object, word: &str, env: &Env) -> Result<Option<Refusal>, &'static str> {
        match target.get("programs") {
            None | Some(Value::Null) => return Err("Cannot convert undefined or null to object"),
            Some(programs) if programs.as_object().is_some_and(|p| p.contains_key(word)) => return Ok(None),
            Some(_) => {}
        }
        let name = client_name(word);
        if is_program_word(word) || named_first_words(&rules_of(target, "allow")).iter().any(|w| w == word) {
            let reason = format!("the client {name} was not found when this target opened, so {word} cannot be used");
            return Ok(Some(Refusal::new(reason, "client not found")));
        }
        if self.late_client(target, word, env).is_some() {
            return Ok(None);
        }
        let reason = format!("the client {name} was not found, so {word} cannot be used");
        Ok(Some(Refusal::new(reason, "client not found")))
    }

    fn judge(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        let words = input.as_str().ok_or_else(not_text).and_then(split_command);
        let words = match words {
            Ok(words) => words,
            Err(error) => {
                let trace = trace_when_marking(|| reader_trace(&error));
                let mut decided = Decided::from(error);
                if let Decision::Refused(refused) = &mut decided.ruled {
                    refused.trace = trace;
                }
                return decided;
            }
        };
        // The block list comes right after the words exist: a blocked command gets the block text, whatever else is
        // wrong with it.
        let block = match read_block(target.get("block")) {
            Ok(block) => block,
            Err(error) => return thrown(error),
        };
        if let Some(blocked) = block_refusal(&words, &block) {
            return blocked.into();
        }
        let allow = match Allow::read(target.get("allow").unwrap_or(&Value::Null)) {
            Ok(allow) => allow,
            Err(error) => return thrown(error),
        };
        let failed = Cell::new(None);
        let check = |args: &[String], named: &[bool], rule: Option<&str>| {
            if let Some(refusal) = words_refusal(writes(target), args, named) {
                return Some(refusal);
            }
            let first = args.first().map_or("", String::as_str);
            match self.client_refusal(target, first, env) {
                Ok(Some(refusal)) => return Some(refusal),
                Ok(None) => {}
                Err(error) => {
                    failed.set(Some(error));
                    return Some(Refusal::new(error, error));
                }
            }
            write_rule_refusal(args, named, rule)
        };
        let ruled = decide_named_with(&words, &allow, check, match_named_flags);
        if let Some(error) = failed.get() {
            return thrown(error.to_owned());
        }
        let sent = match &ruled {
            Decision::Allowed { .. } => true,
            Decision::Refused(refused) => refused.unmatched,
        };
        let mut decided = Decided::from(ruled);
        decided.argv = sent.then_some(words);
        decided
    }

    async fn run(&self, target: &Object, decided: &Decided, ctx: CallCtx<'_>) -> Result<Performed, String> {
        let argv = decided.argv.as_deref().unwrap_or_default();
        let (first, words) = argv.split_first().ok_or("the call has no words")?;
        let Some(program) = self.client_of(target, first, ctx.env) else {
            return Ok(Performed {
                stderr: format!(
                    "could not start the program: the client {} was not found",
                    client_name(first)
                ),
                ..Performed::default()
            });
        };
        let fixed = fixed_args(target).ok_or("the target names no server")?;
        let output = run_client(Client {
            program: &program,
            fixed_args: &fixed,
            words,
            env: ctx.env,
            child_env: &Env::new(),
            folder_paths: &[],
            home_in_work_folder: false,
            timeout: ctx.time_limit,
            max_bytes: ctx.max_bytes,
            stop: Some(ctx.stop),
            kill_at_limit: true,
            files: &[],
            input: None,
        })
        .await
        .map_err(|error| error.to_string())?;
        Ok(Performed {
            exit_code: output.exit_code,
            stdout: output.stdout,
            stderr: output.stderr,
            http_status: None,
            timed_out: output.timed_out,
            truncated: output.truncated,
            cut_off: output.cut_off,
            own_stderr: false,
        })
    }
}

/// The doctor check: kafka-topics --list through the same client and fixed arguments as a call; the detail counts the
/// lines.
async fn check(ctx: CheckCtx<'_>) -> Checkup {
    let answer = |ok, detail| Checkup {
        ok,
        detail,
        way_out: None,
    };
    let target = &ctx.opened.target;
    let private = private_paths(ctx.opened);
    let values = || ctx.secrets.values().map(String::as_str);
    let programs = ctx.opened.extras.get("programs");
    let Some(program) = programs.and_then(|p| p.get("topics")).and_then(Value::as_str) else {
        let hidden = hidden_of(values(), &private);
        return answer(false, shown("kafka-topics was not found", &hidden));
    };
    let Some(fixed) = fixed_args(target) else {
        return answer(false, "the target names no server".to_owned());
    };
    let words = ["--list".to_owned()];
    let stop = ctx.stop.clone();
    let output = run_client(Client {
        program,
        fixed_args: &fixed,
        words: &words,
        env: ctx.env,
        child_env: &Env::new(),
        folder_paths: &[],
        home_in_work_folder: false,
        timeout: ctx.time_limit,
        max_bytes: DOCTOR_MAX_BYTES,
        stop: Some(ctx.stop),
        kill_at_limit: true,
        files: &[],
        input: None,
    })
    .await;
    let output = match output {
        Ok(output) => output,
        Err(error) => return answer(false, shown(&error.to_string(), &hidden_of(values(), &private))),
    };
    let mut forms = private;
    forms.extend(file_passwords(text_of(target, "clientConfig")));
    let hidden = hidden_of(values(), &forms);
    let result = ksp_base::doctor::Checked {
        exit_code: output.exit_code,
        stdout: &output.stdout,
        stderr: &output.stderr,
        timed_out: output.timed_out,
        reason: None,
    };
    let describe = |text: &str| {
        let count = text.split('\n').filter(|line| !js::trim(line).is_empty()).count();
        let noun = if count == 1 { "topic" } else { "topics" };
        Some(format!("{count} {noun}"))
    };
    let verdict = client_verdict(&result, "kafka-topics", &describe, &hidden, *stop.borrow());
    answer(verdict.ok, verdict.detail)
}

impl Kind for KafkaKind {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn definition(&self) -> Value {
        json!({
            "name": "kafka_exec",
            "description": "Run one Kafka command-line client command on a kafka target the user opened. The first word picks the client (topics, groups, configs, acls, log-dirs or broker-api-versions, or another that a rule names); the user fixed the server and the client configuration; give the words that follow, separated by spaces. Each command is checked against the target's allowlist and logged; shell syntax is not accepted.",
            "inputSchema": {
                "type": "object",
                "required": ["target", "command"],
                "additionalProperties": false,
                "properties": {
                    "target": { "type": "string", "description": "Target name from list_targets" },
                    "command": { "type": "string", "description": "The first word (topics, groups, configs, acls, log-dirs or broker-api-versions, or another that a rule names) and the words after it, separated by spaces" },
                    "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 600, "default": 60 },
                },
            },
        })
    }

    fn tool_bullet(&self) -> &'static str {
        "- `kafka_exec { target, command, timeout_seconds? }` - run one allowlisted Kafka client command on a kafka target."
    }

    fn sample(&self) -> Vec<Object> {
        let sample = json!({
            "name": "kafka-prod",
            "bootstrap": "kafka.internal:9093",
            "clientConfig": "~/secrets/kafka-client.properties",
            "binDir": "/opt/kafka/bin",
            "writes": false,
            "description": "production cluster, read only",
            "allow": ["topics --list", "topics --describe --topic *", "groups --list", "groups --describe --group *"],
        });
        sample.as_object().cloned().into_iter().collect()
    }

    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        checks::check_keys(entry, &KAFKA_KEYS, place)?;
        let bootstrap = check_bootstrap(entry.get("bootstrap"), place)?;
        let client_config = optional_path(entry.get("clientConfig"), &format!("{place}: clientConfig"))?;
        let bin_dir = optional_path(entry.get("binDir"), &format!("{place}: binDir"))?;
        let writes = check_writes(entry.get("writes"), place)?;
        let allow = check_kafka_allow(entry, place)?;
        let block = checks::check_block(entry, place)?;
        let description = entry.get("description").filter(|d| !d.is_null()).cloned();
        let mut target = Object::new();
        let mut put = |key: &str, value: Value| target.insert(key.to_owned(), value);
        put("kind", "kafka".into());
        put("name", entry.get("name").cloned().unwrap_or(Value::Null));
        put("bootstrap", bootstrap.into());
        put("clientConfig", client_config);
        put("binDir", bin_dir);
        put("writes", writes.into());
        put("description", description.unwrap_or_else(|| "".into()));
        put("allow", allow.clone().into());
        put("block", block.into());
        let allow = Allow::Rules(allow);
        target.extend(checks::check_review(entry, place, ctx.reviewers, &allow, false)?);
        Ok(target)
    }

    /// A client file from a source (src/credentials.js) is looked up as a secret.
    fn secrets(&self, target: &Object) -> Secrets {
        let config = target.get("clientConfig").filter(|value| is_secret_ref(value));
        Secrets {
            env: config.and_then(Value::as_str).map(str::to_owned).into_iter().collect(),
            ..Secrets::default()
        }
    }

    fn secret_files(&self, entries: &[Object]) -> Vec<String> {
        let files = entries.iter().filter_map(|entry| entry.get("clientConfig"));
        files.filter(|file| !file.is_null()).map(js::to_text).collect()
    }

    fn opening_message(&self, target: &Object, _: Option<&str>) -> String {
        let config = if target.get("clientConfig") == Some(&Value::Null) {
            "no client configuration"
        } else {
            "with a client configuration file"
        };
        let writes = if writes(target) { "on" } else { "off" };
        format!("{}, {config}, writes {writes}", template(target, "bootstrap"))
    }

    /// A client file from a source goes to a private file, whose path stands in the target of the opened entry, so that
    /// the record and each call use it.
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        let located = locate(target, ctx.env);
        Box::pin(async move {
            let located = located.map_err(OpenFailed::from)?;
            let programs = Value::from(located.programs);
            // Node keeps the clients that a call found with the opened target: a new open looks for them again.
            let owner = Self::owner(Some(&programs), target.get("binDir"));
            if let Ok(mut late) = self.late.lock() {
                late.retain(|(of, _), _| *of != owner);
            }
            let mut extras = Object::new();
            extras.insert("programs".into(), programs);
            let mut filled = target.clone();
            if let Some(value) = target.get("clientConfig").filter(|value| is_secret_ref(value)) {
                let made = ctx
                    .files
                    .place(PlaceFile {
                        target: text_of(target, "name").unwrap_or_default(),
                        key: "clientConfig",
                        value: value.as_str().unwrap_or_default(),
                        secrets: ctx.secrets,
                        stop: Some(ctx.stop.clone()),
                    })
                    .await
                    .map_err(OpenFailed::from)?;
                let name = js::path::basename(&made, None);
                let paths: Vec<String> = ctx
                    .files
                    .paths()
                    .into_iter()
                    .filter(|file| file.ends_with(&name))
                    .collect();
                filled.insert("clientConfig".into(), made.into());
                extras.insert("privatePaths".into(), paths.into());
            }
            let note = |name: &String| format!("{name} was not found: calls that need it are refused");
            Ok(Opened {
                target: filled,
                extras,
                notes: located.missing.iter().map(note).collect(),
                ..Opened::default()
            })
        })
    }

    /// The password values of the client file are hidden alone, whatever the source of the file. The file is read at
    /// each call, as the client reads it.
    fn hidden_now(&self, opened: &Opened) -> Vec<String> {
        let mut hidden = private_paths(opened);
        hidden.extend(file_passwords(text_of(&opened.target, "clientConfig")));
        hidden
    }

    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        let target = &opened.target;
        let mut record = Object::new();
        record.insert("kind".into(), "kafka".into());
        let copy = |record: &mut Object, keys: &[&str]| {
            for key in keys {
                if let Some(value) = target.get(*key) {
                    record.insert((*key).to_owned(), value.clone());
                }
            }
        };
        copy(&mut record, &["name", "description", "allow"]);
        let blocks = match target.get("block") {
            Some(Value::Array(rules)) => !rules.is_empty(),
            Some(Value::String(text)) => !text.is_empty(),
            _ => false,
        };
        if blocks {
            copy(&mut record, &["block"]);
        }
        copy(&mut record, &["bootstrap", "clientConfig", "writes", "binDir"]);
        if let Some(programs) = opened.extras.get("programs") {
            record.insert("programs".into(), programs.clone());
        }
        record.insert("state".into(), "up".into());
        if ctx.reviewed {
            record.insert("review".into(), true.into());
        }
        record
    }

    fn down_message(&self, _: &Object, _: &str, _: &Opened) -> String {
        "the call service is not answering".to_owned()
    }

    fn back_message(&self) -> &'static str {
        "the call service is back"
    }

    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        self.judge(target, input, env)
    }

    fn brokered(&self) -> bool {
        true
    }

    fn perform<'a>(
        &'a self,
        target: &'a Object,
        decided: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        Box::pin(self.run(target, decided, ctx))
    }

    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        Box::pin(check(ctx))
    }

    /// A slow pattern; a word rule that writes off stop, or that names an option of the fixed list and leaves its value
    /// open, as its sample shows; such a regex rule where that can be told.
    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        let rules = rules_of(target, "allow");
        let allow = Allow::Rules(rules.clone());
        let block = rules_of(target, "block");
        let writes = writes(target);
        let sample = |words: &[String], rule: &str, _: usize| {
            if words.is_empty() {
                let rule = String::new();
                return Decision::Allowed { rule, trace: None };
            }
            let allow = Allow::Rules(vec![rule.to_owned()]);
            let check = |args: &[String], named: &[bool], _: Option<&str>| words_refusal(writes, args, named);
            decide_named_with(words, &allow, check, match_named_flags)
        };
        let (mut first, dead): (Vec<String>, Vec<String>) = block_warnings(&allow, &block)
            .into_iter()
            .partition(|w| w.starts_with("block["));
        first.extend(never_blocks(&block));
        first.sort_by_key(|w| index_of(w));
        first.extend(allow_warnings(&allow));
        first.extend(field_warnings(&allow, sample));
        first.extend(open_value_warnings(&rules));
        first.extend(dead);
        Some(first)
    }

    fn for_check(&self, target: &Object, ctx: &ForCheckCtx<'_>) -> Result<Object, String> {
        let located = locate(target, ctx.env)?;
        let mut target = target.clone();
        target.insert("programs".into(), located.programs.into());
        Ok(target)
    }

    fn cut_hint(&self) -> Option<&'static str> {
        Some("a narrower command or option")
    }

    fn agent_section(&self, target: &Object) -> String {
        let name = template(target, "name");
        let description = if target.get("description").is_some_and(js::is_truthy) {
            format!(" - {}", template(target, "description"))
        } else {
            String::new()
        };
        let allow = Allow::Rules(rules_of(target, "allow"));
        let now = if writes(target) { "on" } else { "off" };
        let flags: Vec<String> = WRITE_FLAGS.iter().map(|name| format!("--{name}")).collect();
        let flags = flags.join(", ");
        let mut lines = vec![
            format!("### Kafka target `{name}`{description}"),
            String::new(),
            format!(
                "- Tool: `kafka_exec` with `target: \"{name}\"`. The first word picks the client program: `topics` runs kafka-topics, `groups` kafka-consumer-groups, `configs` kafka-configs, `acls` kafka-acls, `log-dirs` kafka-log-dirs and `broker-api-versions` kafka-broker-api-versions. Any other first word is refused, unless a rule of this target writes it: then it runs the client kafka-WORD. Give the words that follow it."
            ),
            format!("- Allowed commands: {}", describe_allow(&allow)),
        ];
        let block = rules_of(target, "block");
        if !block.is_empty() {
            let blocked = describe_block(&block);
            lines.push(format!(
                "- Blocked commands: {blocked} (refused whatever is allowed, and never sent to a reviewer)"
            ));
        }
        lines.push("- The user fixed the server address and the client configuration. ksproxy gives `--bootstrap-server` and, when the user set a client configuration, `--command-config` to every client, so those two are always refused. Other options whose value is a server, a file, a configuration or a property (`--zookeeper`, `--broker-list`, `--config`, `--consumer.config`, `--command-property`, `--producer-props` and the like, and any option whose name holds file, config, propert or props) are refused, unless a rule writes that option and its value. An option that sets properties, such as `--command-property` or `--producer-props`, takes every word after it up to the next word that starts with `-` as its values, and the rule must write each one. A start of such a name, even one letter, counts as that option, such as `--zoo` or `-z` for `--zookeeper`, and so does `--offset` (write it with its value, such as `--offset earliest`); not a start are the everyday options `--topic`, `--group`, `--partition`, `--partitions`, `--max-messages`, `--from-beginning`, `--timeout-ms`, `--replication-factor`, `--entity-name`, `--entity-type` and `--formatter` (but `--topic` of reassign-partitions, which has no such option and takes it as `--topics-to-move-json-file`), and, for the client that has it, `--broker` of configs, `--offsets` of groups and `--consumer`, `--producer` and `--authorizer` of acls; for the six clients of the table a start of a write flag, such as `--del`, is that write flag. A word that points at a file on this machine is refused, unless a rule writes that exact word.".to_owned());
        lines.push(format!(
            "- Write flags ({flags}) are refused unless the user turned writes on for this target and a rule writes the flag at its place in the command, for the six clients above; writes are {now} here. An abbreviation of a write flag, such as `--del`, counts as that flag."
        ));
        lines.push(format!("- {PLAIN_WORDS}"));
        lines.push("- `*` in a rule matches exactly one word and `...` any number of words, never a word that starts with `-`: a flag is allowed only where the user wrote it into a rule, or when the target has a reviewer and it approves a call that no rule matches (never one with a write flag).".to_owned());
        lines.push("- The client runs in an empty folder of its own, removed afterwards, with a small environment. Its output stops at the output limit.".to_owned());
        lines.push(format!(
            "- Messages are produced or consumed only by a client outside the table that a rule names, such as `console-producer` or `console-consumer`, and such a client runs only when writes are on: ksproxy does not know what it does, and even a consumer stores the position of its group on the cluster and may create a topic. Writes are {now} here."
        ));
        if target.get("review") == Some(&Value::Bool(true)) {
            lines.push(shared::REVIEWED.to_owned());
        }
        lines.join("\n")
    }
}
