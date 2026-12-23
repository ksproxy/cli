//! The words of a redis command: the reader, the fixed refusals, and how a rule is matched
//! (src/kinds/redis/words.js). The command name, and the subcommand of a command that has subcommands, are
//! upper-cased in the command and in every word rule before matching; a regex(...) rule sees the command in that form.

use ksp_base::allowlist::{AllowError, Refusal, is_regex_rule, match_named, regex_source};
use ksp_base::js;
use ksp_base::text::clip;
use serde_json::Value;

pub const MAX_COMMAND_BYTES: usize = 4096;
pub const MAX_WORDS: usize = 64;

/// The characters of a word that no rule needs to name, beside the letters and digits.
const PLAIN_SIGNS: &str = "_@%+=:,./-*?[]{}!~^$#&()<>|";
const PLAIN_WORDS: &str = "a redis command is plain words made of letters, digits and _ @ % + = : , . / - * ? [ ] { } ! ~ ^ $ # & ( ) < > |, \
and another character only in a word that a rule names; no rule of this target names it";
const NOT_NAMED: &str = "no rule of this target names it";
const WITH_SUBCOMMANDS: [&str; 15] = [
    "ACL", "CLIENT", "CLUSTER", "COMMAND", "CONFIG", "FUNCTION", "LATENCY", "MEMORY", "MODULE", "OBJECT", "PUBSUB",
    "SCRIPT", "SLOWLOG", "XGROUP", "XINFO",
];

/// Why a command of a group is refused unless a rule names it.
#[derive(Clone, Copy)]
struct Group {
    short: &'static str,
    why: &'static str,
}

const CODE: Group = Group {
    short: "runs server code",
    why: "it runs code on the server",
};
const SERVER: Group = Group {
    short: "server-wide command",
    why: "it changes the whole server or all of its data",
};
const BLOCKING: Group = Group {
    short: "blocking command",
    why: "it blocks or never returns",
};
const CONNECTION: Group = Group {
    short: "connection command",
    why: "ksproxy sets up the connection itself",
};

/// The commands that are refused unless a rule names the command name.
const NEVER: [(Group, &[&str]); 4] = [
    (
        CODE,
        &[
            "EVAL",
            "EVALSHA",
            "EVAL_RO",
            "EVALSHA_RO",
            "FCALL",
            "FCALL_RO",
            "FUNCTION",
            "SCRIPT",
            "MODULE",
            "DEBUG",
            "TFCALL",
            "TFCALLASYNC",
            "TFUNCTION",
            "PFDEBUG",
            "PFSELFTEST",
        ],
    ),
    (
        SERVER,
        &[
            "SHUTDOWN",
            "FLUSHALL",
            "FLUSHDB",
            "SWAPDB",
            "REPLICAOF",
            "SLAVEOF",
            "FAILOVER",
            "MIGRATE",
            "RESTORE",
            "RESTORE-ASKING",
            "SAVE",
            "BGSAVE",
            "BGREWRITEAOF",
            "REPLCONF",
        ],
    ),
    (
        BLOCKING,
        &[
            "MONITOR",
            "SUBSCRIBE",
            "PSUBSCRIBE",
            "SSUBSCRIBE",
            "WAIT",
            "WAITAOF",
            "BLPOP",
            "BRPOP",
            "BLMOVE",
            "BRPOPLPUSH",
            "BZPOPMIN",
            "BZPOPMAX",
            "BLMPOP",
            "BZMPOP",
        ],
    ),
    (
        CONNECTION,
        &[
            "AUTH", "HELLO", "RESET", "QUIT", "SELECT", "MULTI", "EXEC", "WATCH", "DISCARD",
        ],
    ),
];
/// The commands allowed with one of these subcommands, and with another one only when a rule names it.
const ONLY: [(&str, &[&str]); 4] = [
    ("CLUSTER", &["INFO", "NODES", "SLOTS", "SHARDS", "MYID"]),
    ("CONFIG", &["GET"]),
    ("ACL", &["WHOAMI"]),
    ("CLIENT", &["INFO", "ID", "GETNAME"]),
];
const BLOCKING_READS: [&str; 2] = ["XREAD", "XREADGROUP"];
/// A CONFIG GET argument that is a pattern, or a name that holds one of these, can return a credential of the server.
const CONFIG_SECRET_WORDS: [&str; 3] = ["pass", "auth", "masteruser"];
const NO_REPLY: &str = "the server sends no reply to it";
const NO_REPLY_SHORT: &str = "no single reply";

fn group_of(name: &str) -> Option<Group> {
    NEVER
        .iter()
        .find(|(_, names)| names.contains(&name))
        .map(|(group, _)| *group)
}

fn only_of(name: &str) -> Option<&'static [&'static str]> {
    ONLY.iter().find(|(command, _)| *command == name).map(|(_, subs)| *subs)
}

fn is_plain(c: char) -> bool {
    c.is_ascii_alphanumeric() || PLAIN_SIGNS.contains(c)
}

fn describe_char(c: char) -> String {
    let code = u32::from(c);
    if !(0x21..=0x7e).contains(&code) {
        return format!("U+{code:04X}");
    }
    format!("\"{c}\"")
}

fn character_refusal(c: char, why: &str) -> Refusal {
    let shown = describe_char(c);
    Refusal::new(
        format!("character {shown} is not allowed: {why}"),
        format!("character {shown} not allowed"),
    )
}

/// The words of the command as given: a string of at most 4096 bytes, 1 to 64 words split on spaces and tabs, and no
/// control character in any word. The other characters are [`words_refusal`]'s.
pub fn read_command(command: &Value) -> Result<Vec<String>, AllowError> {
    let Some(command) = command.as_str() else {
        return Err(AllowError::new("command must be a string", "invalid command"));
    };
    if command.len() > MAX_COMMAND_BYTES {
        let message = format!("command is longer than {MAX_COMMAND_BYTES} bytes");
        return Err(AllowError::new(message, "command too long"));
    }
    let words: Vec<String> = command
        .split([' ', '\t'])
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    if words.is_empty() {
        return Err(AllowError::new("command is empty", "empty command"));
    }
    if words.len() > MAX_WORDS {
        return Err(AllowError::new(
            format!("command has more than {MAX_WORDS} words"),
            "too many words",
        ));
    }
    // Half of a surrogate pair cannot be in a Rust string.
    if let Some(control) = command.chars().find(|c| c.is_control() && *c != '\t') {
        let why = "a redis command cannot hold a control character, whatever the rules say";
        let refusal = character_refusal(control, why);
        return Err(AllowError::new(refusal.reason, refusal.short));
    }
    Ok(words)
}

fn is_command_name(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn named_at(named: &[bool], i: usize) -> bool {
    named.get(i) == Some(&true)
}

/// None, or the refusal of a character outside the plain set in a word that no rule names, or of a first word that is
/// not a command name. `named[i]` is true when the rule names word i.
pub fn words_refusal(words: &[String], named: &[bool]) -> Option<Refusal> {
    let odd = words
        .iter()
        .enumerate()
        .find(|(i, word)| !named_at(named, *i) && !word.chars().all(is_plain));
    if let Some(c) = odd.and_then(|(_, word)| word.chars().find(|c| !is_plain(*c))) {
        return Some(character_refusal(c, PLAIN_WORDS));
    }
    // The JavaScript tests an absent first word as the text "undefined", which is a name.
    if words.first().is_some_and(|word| !is_command_name(word)) {
        return Some(Refusal::new(
            "the first word must be a command name made of letters, digits, \"_\" and \"-\"",
            "invalid command name",
        ));
    }
    None
}

/// The command name in capitals (ASCII letters only, as redis compares names), and the subcommand too when the command
/// has subcommands. Used on the words of a command and on the words of a word rule alike.
pub fn normalize_words(words: &[String]) -> Vec<String> {
    let mut out = words.to_vec();
    if let Some(first) = out.first_mut() {
        *first = js::ascii_upper(first);
    }
    let has_sub = out
        .first()
        .is_some_and(|name| WITH_SUBCOMMANDS.contains(&name.as_str()));
    if has_sub && let Some(second) = out.get_mut(1) {
        *second = js::ascii_upper(second);
    }
    out
}

/// The words of a word rule, as the words of a command are.
pub(super) fn rule_words(rule: &str) -> Vec<String> {
    let words: Vec<String> = js::split_space(js::trim(rule)).into_iter().map(str::to_owned).collect();
    normalize_words(&words)
}

fn list_of(names: &[String]) -> String {
    match names {
        [rest @ .., last] if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.join(", "),
    }
}

/// The first argument of CONFIG GET (words from index 2) that is a pattern or names a credential and that the rule does
/// not open, in lower case. A rule opens it when it names CONFIG, GET and that argument.
fn config_secret(words: &[String], named: &[bool]) -> Option<String> {
    let opened = |i| named_at(named, 0) && named_at(named, 1) && named_at(named, i);
    words.iter().enumerate().skip(2).find_map(|(i, word)| {
        let lower = js::lower(word);
        let secret = lower.contains(['*', '?', '[', '\\']) || CONFIG_SECRET_WORDS.iter().any(|w| lower.contains(w));
        (!opened(i) && secret).then_some(lower)
    })
}

/// What makes the server send no single reply that ksproxy can read, and why.
struct Transport {
    what: String,
    why: &'static str,
}

impl Transport {
    fn needs(&self) -> String {
        format!("ksproxy cannot read the answer to {}", self.what)
    }
}

/// SYNC and PSYNC (a raw copy of the data), CLIENT REPLY OFF and SKIP, and REPLCONF with ACK or GETACK (no reply).
fn no_reply(words: &[String]) -> Option<Transport> {
    let upper: Vec<String> = words.iter().map(|w| js::ascii_upper(w)).collect();
    let at = |i: usize| upper.get(i).map(String::as_str);
    let found = |what: String, why| Some(Transport { what, why });
    let first = at(0)?;
    if first == "SYNC" || first == "PSYNC" {
        return found(
            first.to_owned(),
            "the server answers it with a raw copy of its data, not with a reply",
        );
    }
    if first == "CLIENT"
        && at(1) == Some("REPLY")
        && let Some(how @ ("OFF" | "SKIP")) = at(2)
    {
        return found(format!("CLIENT REPLY {how}"), NO_REPLY);
    }
    if first != "REPLCONF" {
        return None;
    }
    let ack = upper.iter().skip(1).find(|w| *w == "ACK" || *w == "GETACK")?;
    found(format!("REPLCONF {ack}"), NO_REPLY)
}

/// None, or the refusal of a command that is refused whatever the rules say (with `needs` for the warning), or of a
/// closed command that the rule does not open. `named[i]` is true when the rule names word i: a command of `NEVER` opens
/// when its name is named, a subcommand outside `ONLY` when the name and the subcommand are, a CONFIG GET argument when
/// CONFIG, GET and the argument are, and BLOCK of XREAD or XREADGROUP when the name and every BLOCK word are.
pub fn fixed_refusal(words: &[String], named: &[bool]) -> Option<Refusal> {
    if let Some(transport) = no_reply(words) {
        let reason = format!(
            "{} is never allowed on a redis target, whatever the rules say: ksproxy reads one reply to each command, and {}",
            transport.what, transport.why
        );
        return Some(Refusal::new(reason, NO_REPLY_SHORT).needs(transport.needs()));
    }
    let name = js::ascii_upper(words.first()?);
    let closed = |what: String, why: &str, short: &str| {
        Some(Refusal::new(
            format!("{what} is not allowed here: {why}, and {NOT_NAMED}"),
            short,
        ))
    };
    if let Some(group) = group_of(&name) {
        return if named_at(named, 0) {
            None
        } else {
            closed(name, group.why, group.short)
        };
    }
    if let Some(only) = only_of(&name) {
        let sub = words.get(1).map(|w| js::ascii_upper(w));
        if name == "CONFIG" && sub.as_deref() == Some("GET") {
            let secret = config_secret(words, named)?;
            return closed(
                format!("CONFIG GET {}", clip(&secret, 40)),
                "a pattern or a name that holds pass, auth or masteruser can return credentials",
                "config pattern or credential refused",
            );
        }
        if sub.as_deref().is_some_and(|s| only.contains(&s)) {
            return None;
        }
        if named_at(named, 0) && (sub.is_none() || named_at(named, 1)) {
            return None;
        }
        let allowed: Vec<String> = only.iter().map(|s| format!("{name} {s}")).collect();
        let what = match &sub {
            None => format!("{name} without a subcommand"),
            Some(sub) => format!("{name} {sub}"),
        };
        let be = if allowed.len() == 1 { "is" } else { "are" };
        let why = format!("of {name} only {} {be} open to every rule", list_of(&allowed));
        return closed(what, &why, "subcommand not allowed");
    }
    if BLOCKING_READS.contains(&name.as_str()) {
        let mut blocks = words
            .iter()
            .enumerate()
            .filter(|(_, w)| js::ascii_upper(w) == "BLOCK")
            .peekable();
        if blocks.peek().is_some() && !(named_at(named, 0) && blocks.all(|(i, _)| named_at(named, i))) {
            return closed(format!("{name} with BLOCK"), BLOCKING.why, BLOCKING.short);
        }
    }
    None
}

/// The refusal of the words of a command (as given) and of its normalised words for what the rule names.
pub fn command_refusal(given: &[String], words: &[String], named: &[bool]) -> Option<Refusal> {
    words_refusal(given, named).or_else(|| fixed_refusal(words, named))
}

/// None when the rule does not match the normalised words or has no such way of matching, else for each word whether way
/// number `way` of the rule names it. A word rule (one way) is normalised the same way first.
pub fn match_command_named(words: &[String], rule: &str, way: usize) -> Option<Vec<bool>> {
    if is_regex_rule(rule) {
        return match_named(words, rule, way);
    }
    match_named(words, &rule_words(rule).join(" "), way)
}

/// The whole words of the plain start of a regex rule, or None when that is not sure: no bar in the pattern, and no
/// word, or an empty word, in the start. A word there is whole when a space follows it, or the end of the pattern. A
/// last character with a quantifier after it does not count.
fn plain_start_words(rule: &str) -> Option<Vec<String>> {
    let source = regex_source(rule);
    if source.contains('|') {
        return None;
    }
    let plain = |c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ' ' || c == '-');
    let mut end = source.find(plain).unwrap_or(source.len());
    let rest = source.get(end..).unwrap_or_default();
    if rest.starts_with(['?', '*', '+', '{']) {
        end = end.saturating_sub(1);
    }
    let start = source.get(..end).unwrap_or_default();
    let mut words: Vec<String> = start.split(' ').map(str::to_owned).collect();
    if start.len() != source.len() {
        words.pop();
    }
    (!words.is_empty() && !words.iter().any(String::is_empty)).then_some(words)
}

/// The needs text of a regex rule that can never allow anything because every command it matches starts with words of
/// the transport list, or None when that is not sure.
pub fn regex_rule_needs(rule: &str) -> Option<String> {
    if !is_regex_rule(rule) {
        return None;
    }
    let words = plain_start_words(rule)?;
    if normalize_words(&words) != words {
        return None;
    }
    no_reply(&words).map(|transport| transport.needs())
}

/// Steps through a pattern text and gives each bracket and bar that is outside a class and an escape, with its depth
/// after a `(` and before a `)`.
fn structure(text: &str) -> impl Iterator<Item = (usize, char, i64)> + '_ {
    let mut depth = 0_i64;
    let mut in_class = false;
    let mut escaped = false;
    text.char_indices().filter_map(move |(i, c)| {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if in_class {
            in_class = c != ']';
        } else if c == '[' {
            in_class = true;
        } else if c == '(' {
            depth += 1;
            return Some((i, c, depth));
        } else if c == ')' {
            depth -= 1;
            return Some((i, c, depth));
        } else if c == '|' {
            return Some((i, c, depth));
        }
        None
    })
}

/// The alternatives of a pattern text at the top level.
fn top_alternatives(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut from = 0;
    for (i, c, depth) in structure(text) {
        if c == '|' && depth == 0 {
            parts.push(text.get(from..i).unwrap_or_default());
            from = i + 1;
        }
    }
    parts.push(text.get(from..).unwrap_or_default());
    parts
}

/// The index of the bracket that closes the group that opens at the start of the text, or the length of the text.
fn group_end(text: &str) -> usize {
    structure(text)
        .find(|(_, c, depth)| *c == ')' && *depth == 0)
        .map_or(text.len(), |(i, ..)| i)
}

/// A `?`, `*` or `{0` after a thing makes it one that may be left out.
fn is_optional(rest: &str) -> bool {
    rest.starts_with('?') || rest.starts_with('*') || rest.starts_with("{0")
}

/// The length of the opening of a plain group at the start of the text: `(`, `(?:` or `(?<name>`.
fn plain_group_head(text: &str) -> Option<usize> {
    let rest = text.strip_prefix('(')?;
    if rest.starts_with("?:") {
        return Some(3);
    }
    if let Some(name) = rest.strip_prefix("?<")
        && let Some(end) = name.find('>')
    {
        let name = name.get(..end).unwrap_or_default();
        let mut chars = name.chars();
        let first = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
        if first && chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Some(end + 4);
        }
    }
    // Any other group that starts with "?" is not sure.
    (!rest.starts_with('?')).then_some(1)
}

/// True when every match of this alternative must begin with a literal letter a to z.
fn begins_small(alternative: &str) -> bool {
    let text = alternative.strip_prefix('^').unwrap_or(alternative);
    if text.starts_with(|c: char| c.is_ascii_lowercase()) {
        return !is_optional(text.get(1..).unwrap_or_default());
    }
    let Some(head) = plain_group_head(text) else {
        return false;
    };
    let end = group_end(text);
    if is_optional(text.get(end + 1..).unwrap_or_default()) {
        return false;
    }
    top_alternatives(text.get(head..end).unwrap_or_default())
        .into_iter()
        .all(begins_small)
}

/// Whether a regex rule can never match because every command it matches would have to begin with a small letter a to z,
/// or because its plain start writes the command name, or a subcommand, with such a letter.
pub fn regex_rule_case(rule: &str) -> bool {
    if !is_regex_rule(rule) {
        return false;
    }
    if top_alternatives(regex_source(rule)).into_iter().all(begins_small) {
        return true;
    }
    let Some(words) = plain_start_words(rule) else {
        return false;
    };
    let small = |w: &String| w.contains(|c: char| c.is_ascii_lowercase());
    words.first().is_some_and(small)
        || (words.first().is_some_and(|w| WITH_SUBCOMMANDS.contains(&w.as_str())) && words.get(1).is_some_and(small))
}

/// The everyday command names, used only for the warning of [`regex_rule_word`], never for a decision.
const COMMON: [&str; 45] = [
    "GET",
    "SET",
    "DEL",
    "MGET",
    "MSET",
    "KEYS",
    "SCAN",
    "TYPE",
    "INFO",
    "EXPIRE",
    "TTL",
    "INCR",
    "DECR",
    "HGET",
    "HSET",
    "HGETALL",
    "HDEL",
    "LPUSH",
    "RPUSH",
    "LPOP",
    "RPOP",
    "LRANGE",
    "SADD",
    "SREM",
    "SMEMBERS",
    "ZADD",
    "ZRANGE",
    "ZREM",
    "PUBLISH",
    "SUBSCRIBE",
    "FLUSHDB",
    "FLUSHALL",
    "EVAL",
    "UNLINK",
    "RENAME",
    "EXISTS",
    "APPEND",
    "GETDEL",
    "PING",
    "ECHO",
    "SORT",
    "TIME",
    "DBSIZE",
    "SYNC",
    "PSYNC",
];

/// The command names that the kind has lists for, and the everyday ones.
fn is_known(name: &str) -> bool {
    group_of(name).is_some()
        || only_of(name).is_some()
        || WITH_SUBCOMMANDS.contains(&name)
        || BLOCKING_READS.contains(&name)
        || COMMON.contains(&name)
}

/// The text with each match of `find` put in the place of one space. `find` gives the length of a match at the start.
fn blanked(text: &str, find: impl Fn(&str) -> Option<usize>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let skip = find(rest).filter(|len| *len > 0);
        out.push(if skip.is_some() { ' ' } else { c });
        rest = rest.get(skip.unwrap_or(c.len_utf8())..).unwrap_or_default();
    }
    out
}

/// `\\k<[^>]*>|\\.`: a reference to a group, or an escape.
fn escape_length(text: &str) -> Option<usize> {
    let after = text.strip_prefix('\\')?;
    if let Some(name) = after.strip_prefix("k<")
        && let Some(end) = name.find('>')
    {
        return Some(end + 4);
    }
    let c = after.chars().next()?;
    (!matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')).then(|| 1 + c.len_utf8())
}

/// `\[[^\]]*\]`: a class.
fn class_length(text: &str) -> Option<usize> {
    text.strip_prefix('[')?.find(']').map(|end| end + 2)
}

/// A flags group that turns the flag i on, as `(?i:` and `(?si:`.
fn ignores_case(text: &str) -> bool {
    text.split("(?").skip(1).any(|after| {
        let end = after.find(|c: char| !c.is_ascii_lowercase()).unwrap_or(after.len());
        let (flags, rest) = after.split_at(end);
        flags.contains('i') && rest.starts_with(['-', ':'])
    })
}

/// The text with the name taken out of each named group.
fn without_group_names(text: &str) -> String {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    let mut parts = text.split("(?<");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let end = part.find(|c| !word(c)).unwrap_or(part.len());
        let (name, rest) = part.split_at(end);
        match rest.strip_prefix('>') {
            Some(after) if name.starts_with(|c: char| !c.is_ascii_digit()) => {
                out.push('(');
                out.push_str(after);
            }
            _ => {
                out.push_str("(?<");
                out.push_str(part);
            }
        }
    }
    out
}

/// The first whole word in small letters that a regex rule writes and that is a command name of the kind. Such a rule
/// can match that word only as another word of the command, such as a key.
pub fn regex_rule_word(rule: &str) -> Option<String> {
    if !is_regex_rule(rule) {
        return None;
    }
    let text = blanked(&blanked(regex_source(rule), escape_length), class_length);
    if ignores_case(&text) {
        return None;
    }
    let text = without_group_names(&text);
    let runs: Vec<&str> = text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .filter(|run| !run.is_empty())
        .collect();
    let found = runs.iter().find(|run| {
        let upper = js::ascii_upper(run);
        !run.contains(|c: char| c.is_ascii_uppercase())
            && run.contains(|c: char| c.is_ascii_lowercase())
            && is_known(&upper)
            && !runs.contains(&upper.as_str())
    });
    found.map(|run| (*run).to_owned())
}
