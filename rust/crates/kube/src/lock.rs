//! What the kubectl proxy of a target rejects, and what a rule opens (`rejectPaths`, `lockWarnings` and
//! `blockRuleWarnings` of src/kinds/kubernetes/cluster.js).

use crate::gate::{self, CONTAINER_VERBS, KubeReach, Options, flag_name, secret_word, takes_no_value};
use crate::reading::{
    Item, NoSamples, Reading, Sample, alternative_items, pattern_readings, pattern_samples, piece_runs,
    spaces_as_separators, split_top,
};
use ksp_base::allowlist::{self, Allow};
use ksp_base::block::block_warnings;
use ksp_base::{Env, js};
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::HashSet;

/// The words that a rule may be told to write first, for each path that a verb opens.
#[derive(Clone, Copy)]
enum Guard {
    Verbs(&'static [&'static str]),
    Secrets,
    Tokens,
}

struct Reject {
    path: &'static str,
    name: &'static str,
    guard: Guard,
}

const REJECTS: [Reject; 5] = [
    Reject {
        path: "^/api/.*/pods/.*/exec",
        name: "exec",
        guard: Guard::Verbs(&["exec", "cp"]),
    },
    Reject {
        path: "^/api/.*/pods/.*/attach",
        name: "attach",
        guard: Guard::Verbs(&["attach", "run", "debug"]),
    },
    Reject {
        path: "^/api/.*/pods/.*/portforward",
        name: "port-forward",
        guard: Guard::Verbs(&["port-forward"]),
    },
    Reject {
        path: "^/api/.*/secrets",
        name: "secrets",
        guard: Guard::Secrets,
    },
    Reject {
        path: "^/api/.*/serviceaccounts/.*/token",
        name: "tokens",
        guard: Guard::Tokens,
    },
];

/// The paths that kubectl proxy rejects when no rule opens one.
pub fn reject_paths_all() -> String {
    REJECTS.map(|entry| entry.path).join(",")
}

const NO_RESOURCE_VERBS: [&str; 11] = [
    "explain",
    "version",
    "api-resources",
    "api-versions",
    "auth",
    "cluster-info",
    "completion",
    "options",
    "plugin",
    "kustomize",
    "proxy",
];
/// The verbs whose words name a pod, a container, a node or a local path, never a resource type.
const POD_VERBS: [&str; 8] = ["exec", "attach", "port-forward", "cp", "run", "debug", "logs", "top"];

/// Whether the first token of a reading is a verb that reads a resource type.
fn resource_verb(verb: Option<&str>) -> bool {
    // As the JavaScript, which reads a missing token as the text "undefined".
    let verb = verb.unwrap_or("undefined");
    verb == "*"
        || (!verb.is_empty()
            && verb.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
            && !NO_RESOURCE_VERBS.contains(&verb)
            && verb != "config"
            && !POD_VERBS.contains(&verb))
}

/// The words of a reading that stand where kubectl reads a resource.
fn resource_words(tokens: &[String]) -> Vec<String> {
    let mut words = Vec::new();
    let mut ended = false;
    let mut i = 1;
    while let Some(token) = tokens.get(i).filter(|token| *token != "...") {
        if !ended && token == "--" {
            ended = true;
        } else if !ended && token.starts_with('-') && token != "-" {
            let name = flag_name(token);
            let logs = name == "-f" && tokens.first().is_some_and(|verb| verb == "logs");
            if !token.contains('=') && !takes_no_value(&name) && !logs {
                i += 1;
            }
        } else {
            words.push(token.as_str());
        }
        i += 1;
    }
    let plain = |word: &str| if word == "\\*" { "*" } else { word }.to_owned();
    let first = words.first().filter(|word| **word != "*").map(|word| plain(word));
    let typed = words
        .iter()
        .skip(1)
        .filter(|word| **word != "*" && word.contains('/'))
        .map(|word| plain(word));
    first.into_iter().chain(typed).collect()
}

fn open_secret(word: &str) -> bool {
    word.split(',').any(gate::is_secret_word)
}

impl Guard {
    /// Whether a reading opens the path.
    fn opens(self, tokens: &[String]) -> bool {
        let first = tokens.first().map(String::as_str);
        match self {
            Guard::Verbs(verbs) => first.is_some_and(|verb| verbs.contains(&verb)),
            Guard::Secrets => resource_verb(first) && resource_words(tokens).iter().any(|word| open_secret(word)),
            Guard::Tokens => first == Some("create") && resource_words(tokens).first().is_some_and(|w| w == "token"),
        }
    }
}

/// The rules of an allow list by their index; one that is no text is empty.
fn texts(allow: &Value) -> Vec<Option<String>> {
    let list = allow.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().map(|rule| rule.as_str().map(str::to_owned)).collect()
}

/// The indexes of the allow rules that a block rule makes dead.
fn dead_rules(rules: &[Option<String>], block: &[String]) -> HashSet<usize> {
    let allow = Allow::Rules(rules.iter().map(|rule| rule.clone().unwrap_or_default()).collect());
    block_warnings(&allow, block)
        .iter()
        .filter_map(|warning| {
            let rest = warning.strip_prefix("allow[")?;
            rest.split_once(']')?.0.parse().ok()
        })
        .collect()
}

fn readings(rule: &str) -> Vec<Reading> {
    if allowlist::is_regex_rule(rule) {
        return pattern_readings(allowlist::regex_source(rule));
    }
    let tokens = js::split_space(js::trim(rule)).into_iter().map(str::to_owned).collect();
    vec![Reading {
        tokens,
        alternative: None,
    }]
}

/// The sample commands of a reading, for the gate to try.
fn samples(rule: &str, reading: &Reading) -> Result<Vec<Sample>, NoSamples> {
    let Some(alternative) = &reading.alternative else {
        let kept: Vec<&String> = reading.tokens.iter().filter(|token| *token != "...").collect();
        let open = (0..kept.len()).filter(|k| kept.get(*k).is_some_and(|t| *t == "*"));
        let ends = reading.tokens.iter().enumerate().filter(|(_, token)| *token == "...");
        return Ok(vec![Sample {
            args: allowlist::rule_sample(rule, "x").unwrap_or_default(),
            open: open.collect(),
            ends: ends
                .map(|(k, _)| reading.tokens.iter().take(k).filter(|t| *t != "...").count())
                .collect(),
        }]);
    };
    pattern_samples(alternative)
}

/// The words put in the place of a word that the rule does not write.
const TRIED_WORDS: [&str; 13] = [
    "x", "web1", "-A", "-w", "-n", "-i", "-o", "json", "8080", "web1:/a", "/tmp/a", "a=b", "--",
];

/// Whether the gate refuses a sample under the rule for sure, so that no command of its way through the rule passes.
/// None when the gate cannot be run: ksproxy's own folders are not known.
fn refused_for_sure(rule: &str, sample: &Sample, env: &Env) -> Option<bool> {
    let whole = sample.open.is_empty() && sample.ends.is_empty();
    let reach = KubeReach::new(env).ok()?;
    let empty = json!([]);
    let allow = Allow::Rules(vec![rule.to_owned()]);
    let refused = |args: &[String]| {
        let (sure, matched) = (Cell::new(true), Cell::new(false));
        let decision = allowlist::decide_named(args, &allow, |words, named, tried| {
            let options = Options {
                manifest_roots: &empty,
                file_roots: &empty,
                protected: None,
                protected_problem: false,
                env,
            };
            let found = gate::hard_refusal(words, named, tried, &options, &reach);
            if tried.is_some() {
                matched.set(true);
                if found
                    .as_ref()
                    .is_some_and(|gate| !gate.never && (!whole || gate.refusal.needs.is_some()))
                {
                    sure.set(false);
                }
            }
            found.map(|gate| gate.refusal)
        });
        let unsure = match &decision {
            allowlist::Decision::Allowed { .. } => true,
            allowlist::Decision::Refused(refused) => ["too long", "too open", "too slow"]
                .iter()
                .any(|text| refused.reason.contains(text)),
        };
        if unsure {
            return false;
        }
        sure.get() && (matched.get() || !allowlist::is_regex_rule(rule))
    };
    if !refused(&sample.args) {
        return Some(false);
    }
    let open = sample.open.iter().all(|k| {
        TRIED_WORDS.iter().all(|word| {
            let mut args = sample.args.clone();
            match args.get_mut(*k) {
                Some(arg) => (*word).clone_into(arg),
                None => return false,
            }
            refused(&args)
        })
    });
    let ends = open
        && sample.ends.iter().all(|k| {
            TRIED_WORDS.iter().all(|word| {
                let mut args = sample.args.clone();
                args.insert((*k).min(args.len()), (*word).to_owned());
                refused(&args)
            })
        });
    Some(ends)
}

/// How a rule stands to a path.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Open,
    /// Readings open it, but the gate refuses every command of them.
    Refused,
    Closed,
}

fn path_state(guard: Guard, rule: &str, env: &Env) -> State {
    let readings = readings(rule);
    let mut opening = readings
        .iter()
        .filter(|reading| guard.opens(&reading.tokens))
        .peekable();
    if opening.peek().is_none() {
        return State::Closed;
    }
    let open = opening.any(|reading| match samples(rule, reading) {
        Ok(samples) => !samples
            .iter()
            .all(|sample| refused_for_sure(rule, sample, env) == Some(true)),
        Err(NoSamples::Unknown) => true,
        Err(NoSamples::Unmade) => false,
    });
    if open { State::Open } else { State::Refused }
}

/// The `--reject-paths` value of the proxy of a target: the paths that no rule of its allow opens, or `^$`. `env` is
/// that of the process.
pub fn reject_paths(allow: &Value, block: &[String], env: &Env) -> String {
    let rules = texts(allow);
    let dead = if allow.is_array() {
        dead_rules(&rules, block)
    } else {
        HashSet::new()
    };
    let live: Vec<&String> = rules
        .iter()
        .enumerate()
        .filter(|(i, _)| !dead.contains(i))
        .filter_map(|(_, rule)| rule.as_ref())
        .collect();
    let kept: Vec<&str> = REJECTS
        .iter()
        .filter(|entry| {
            !live
                .iter()
                .any(|rule| path_state(entry.guard, rule, env) == State::Open)
        })
        .map(|entry| entry.path)
        .collect();
    if kept.is_empty() {
        "^$".to_owned()
    } else {
        kept.join(",")
    }
}

fn mentions_secret(word: &str) -> bool {
    secret_word(word)
        || word
            .split('/')
            .any(|part| part.eq_ignore_ascii_case("secret") || part.eq_ignore_ascii_case("secrets"))
}

/// The words of a rule without those after "--" of exec, run and debug.
fn command_part(mut words: Vec<String>) -> Vec<String> {
    let container = words.first().is_some_and(|w| CONTAINER_VERBS.contains(&w.as_str()));
    if let Some(dash) = words.iter().position(|w| w == "--").filter(|_| container) {
        words.truncate(dash);
    }
    words
}

/// The words that a rule names; with `answer` None, the pieces of a regex rule for which it is not known.
fn named_words(rule: &str, answer: Option<bool>) -> Vec<String> {
    if !allowlist::is_regex_rule(rule) {
        if answer.is_none() {
            return Vec::new();
        }
        let tokens = js::split_space(js::trim(rule)).into_iter().map(str::to_owned).collect();
        return command_part(tokens)
            .into_iter()
            .filter(|token| token != "*" && token != "...")
            .map(|token| if token == "\\*" { "*".to_owned() } else { token })
            .collect();
    }
    let source = allowlist::regex_source(rule);
    let mut pieces: Vec<String> = Vec::new();
    for alternative in split_top(source, '|') {
        let words = split_words(&alternative).into_iter().map(|piece| {
            let prefix = crate::reading::group_prefix(&piece);
            unescape_signs(&prefix)
        });
        pieces.extend(command_part(words.collect()));
    }
    let mut seen = HashSet::new();
    pieces
        .into_iter()
        .filter(|word| seen.insert(word.clone()))
        .filter(|word| allowlist::named_in_pattern(word, source) == answer)
        .collect()
}

/// `split(/(?<!\\)[\s()|^$]+/)` without the empty pieces.
fn split_words(text: &str) -> Vec<String> {
    let separator = |c: char| js::is_space(c) || "()|^$".contains(c);
    let mut pieces = Vec::new();
    let mut piece = String::new();
    let mut previous = None;
    let mut cutting = false;
    for c in text.chars() {
        if separator(c) && (cutting || previous != Some('\\')) {
            cutting = true;
            if !piece.is_empty() {
                pieces.push(std::mem::take(&mut piece));
            }
        } else {
            cutting = false;
            piece.push(c);
        }
        previous = Some(c);
    }
    if !piece.is_empty() {
        pieces.push(piece);
    }
    pieces
}

/// `replace(/\\([^A-Za-z0-9])/g, '$1')`.
fn unescape_signs(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match chars.peek() {
            Some(n) if c == '\\' && !n.is_ascii_alphanumeric() => {
                out.extend(chars.next());
            }
            _ => out.push(c),
        }
    }
    out
}

/// The runs of the verb piece and of the resource pieces of one alternative.
struct Held {
    verbs: Vec<String>,
    resources: Vec<String>,
}

fn held_places(rule: &str) -> Vec<Held> {
    if !allowlist::is_regex_rule(rule) || crate::reading::no_reading(allowlist::regex_source(rule)) {
        return Vec::new();
    }
    split_top(allowlist::regex_source(rule), '|')
        .iter()
        .map(|alternative| {
            let texts: Vec<String> = alternative_items(&spaces_as_separators(alternative))
                .into_iter()
                .filter_map(|item| match item {
                    Item::Text { text, .. } => Some(text),
                    _ => None,
                })
                .collect();
            Held {
                verbs: piece_runs(texts.first().map_or("", String::as_str), false),
                resources: resource_words(&texts)
                    .iter()
                    .flat_map(|text| piece_runs(text, true))
                    .collect(),
            }
        })
        .collect()
}

fn held_text(word: &str, path: &str) -> String {
    format!(
        "this rule holds \"{word}\", but not as plain text that stands apart, so no command names it and the proxy keeps {path} closed; if it is meant, write it as plain text, with a plain space or an end of the pattern on each side, or a plain \",\" between resources"
    )
}

impl Reject {
    /// The warning of a rule that names the guarded thing but opens nothing.
    fn writes(&self, words: &[String]) -> Option<String> {
        let has = |word: &str| words.iter().any(|w| w == word);
        match self.guard {
            Guard::Verbs(verbs) => {
                let verb = verbs.iter().find(|verb| has(verb))?;
                Some(format!(
                    "this rule names \"{verb}\", but not as its verb, so the proxy keeps {} closed; if \"{verb}\" is meant as the command, write it first, alone between plain spaces",
                    self.name
                ))
            }
            Guard::Secrets => {
                let word = words.iter().find(|word| mentions_secret(word))?;
                Some(format!(
                    "this rule names \"{word}\", but not as a resource that a verb reads, so the proxy keeps secrets closed; if a command of this rule should read secrets, write the verb and the resource first, alone between plain spaces (for example get secrets)"
                ))
            }
            Guard::Tokens => (has("create") && has("token")).then(|| {
                "this rule names \"create\" and \"token\", but not as create token, so the proxy keeps tokens closed; if a command of this rule should make a token, write create token first, alone between plain spaces".to_owned()
            }),
        }
    }

    /// The warning of a rule that holds the guarded thing where no command can get it named.
    fn holds(&self, held: &Held, unnamed: &dyn Fn(&str) -> bool) -> Option<String> {
        match self.guard {
            Guard::Verbs(verbs) => {
                let verb = verbs
                    .iter()
                    .find(|verb| held.verbs.iter().any(|w| w == *verb) && unnamed(verb))?;
                Some(held_text(verb, self.name))
            }
            Guard::Secrets => {
                if !held.verbs.is_empty() && !held.verbs.iter().any(|v| resource_verb(Some(v))) {
                    return None;
                }
                let word = held.resources.iter().find(|run| {
                    (run.eq_ignore_ascii_case("secret") || run.eq_ignore_ascii_case("secrets")) && unnamed(run)
                })?;
                Some(held_text(word, "secrets"))
            }
            Guard::Tokens => {
                if !held.verbs.iter().any(|v| v == "create") || held.resources.first().is_none_or(|r| r != "token") {
                    return None;
                }
                let word = ["token", "create"].into_iter().find(|word| unnamed(word))?;
                Some(held_text(word, "tokens"))
            }
        }
    }
}

/// The warnings of the rules that name a thing that a path guards but do not open that path, or that hold it where no
/// command can get it named.
pub fn lock_warnings(allow: &Value, block: &[String], env: &Env) -> Vec<String> {
    if !allow.is_array() {
        return Vec::new();
    }
    let rules = texts(allow);
    let dead = dead_rules(&rules, block);
    let states: Vec<[State; 5]> = rules
        .iter()
        .enumerate()
        .map(|(i, rule)| {
            REJECTS.each_ref().map(|entry| match rule {
                Some(rule) if !dead.contains(&i) => path_state(entry.guard, rule, env),
                _ => State::Closed,
            })
        })
        .collect();
    let opened: [bool; 5] = std::array::from_fn(|e| states.iter().any(|s| s.get(e) == Some(&State::Open)));
    let mut out = Vec::new();
    for (i, (rule, state)) in rules.iter().zip(&states).enumerate() {
        let Some(rule) = rule.as_ref().filter(|_| !dead.contains(&i)) else {
            continue;
        };
        let words = named_words(rule, Some(true));
        let unknown = named_words(rule, None);
        let places = held_places(rule);
        let source = if allowlist::is_regex_rule(rule) {
            allowlist::regex_source(rule)
        } else {
            ""
        };
        let unnamed = |word: &str| allowlist::named_in_pattern(word, source) == Some(false);
        let all: Vec<String> = words.iter().chain(&unknown).cloned().collect();
        for (e, entry) in REJECTS.iter().enumerate() {
            if opened.get(e) == Some(&true) || state.get(e) != Some(&State::Closed) {
                continue;
            }
            let warning = entry
                .writes(&words)
                .or_else(|| {
                    entry.writes(&all).map(|_| {
                        format!(
                            "this rule is too long for ksproxy to read for the proxy lock, so the proxy keeps {name} closed; if a command of this rule needs {name}, write that command in a shorter rule of its own",
                            name = entry.name
                        )
                    })
                })
                .or_else(|| places.iter().find_map(|held| entry.holds(held, &unnamed)));
            out.extend(warning.map(|warning| format!("allow[{i}]: {warning}")));
        }
    }
    out
}

const NEVER_CONTROL: &str = "this pattern needs a control character or a line break, but a call with one in an argument is refused before the block list, so it matches nothing";
const NEVER_KUBECTL: &str = "this rule starts with \"kubectl\", but the words of a call start with the verb, so it can match only a call whose first argument starts with \"kubectl\"; the gate refuses an unknown verb unless a rule of allow writes it. Write the verb first, for example delete ...";
const NEVER_CAPITAL: &str = "the first word of this rule has a capital letter, but the verbs of kubectl are in small letters, so it can match only a call whose verb has one; the gate refuses an unknown verb unless a rule of allow writes it. Write the verb in small letters, for example delete ...";
const NEVER_FLAG: &str = "the first word of this rule starts with \"-\", but the verb must come first, so it can match only a call that starts with a flag, and the gate always refuses such a call. Write the verb first, for example get ... -n shop";

fn is_control(c: char) -> bool {
    c <= '\u{1f}' || ('\u{7f}'..='\u{9f}').contains(&c)
}

/// The length of an escape at the start that writes a control character:
/// `\\(?:[nrtvf]|x(?:[01]h|7F|[89]h)|u00(?:[01]h|7F|[89]h))`.
fn control_escape(chars: &[char]) -> usize {
    let at = |i: usize| chars.get(i).copied().unwrap_or('\0');
    if at(0) != '\\' {
        return 0;
    }
    let code = |i: usize| {
        let (high, low) = (at(i), at(i + 1));
        (matches!(high, '0' | '1' | '8' | '9') && low.is_ascii_hexdigit()) || (high == '7' && matches!(low, 'F' | 'f'))
    };
    match at(1) {
        'n' | 'r' | 't' | 'v' | 'f' => 2,
        'x' if code(2) => 4,
        'u' if at(2) == '0' && at(3) == '0' && code(4) => 6,
        _ => 0,
    }
}

/// What every match of a regex rule starts with, when that is sure: the plain characters from its start, whether one of
/// them is a control character, and whether the pattern holds nothing more.
fn leading_text(source: &str) -> (Vec<(String, bool)>, bool) {
    if split_top(source, '|').len() > 1 {
        return (Vec::new(), false);
    }
    let chars: Vec<char> = source.chars().collect();
    let mut items = Vec::new();
    let mut i = usize::from(chars.first() == Some(&'^'));
    loop {
        let escape = control_escape(chars.get(i..).unwrap_or_default());
        if escape > 0 {
            let text: String = chars.get(i..i + escape).unwrap_or_default().iter().collect();
            items.push((text, true));
            i += escape;
            continue;
        }
        match chars.get(i) {
            Some(&c) if c.is_ascii_alphanumeric() || "_-/,=: @%".contains(c) || is_control(c) => {
                items.push((c.to_string(), is_control(c)));
                i += 1;
            }
            _ => break,
        }
    }
    let next = chars.get(i);
    if next.is_some_and(|c| "*+?{".contains(*c)) {
        items.pop();
        return (items, false);
    }
    let ended = i == chars.len() || (next == Some(&'$') && i + 1 == chars.len());
    (items, ended)
}

/// Why a block rule can only match a call that the gate refuses.
fn never_matches(rule: &str) -> Option<&'static str> {
    let (word, complete) = if allowlist::is_regex_rule(rule) {
        let (items, ended) = leading_text(allowlist::regex_source(rule));
        if items.iter().any(|(_, control)| *control) {
            return Some(NEVER_CONTROL);
        }
        let head: String = items.into_iter().map(|(text, _)| text).collect();
        match head.split_once(' ') {
            Some((word, _)) => (word.to_owned(), true),
            None => (head, ended),
        }
    } else {
        let first = js::split_space(js::trim(rule)).first().copied().unwrap_or_default();
        (first.to_owned(), true)
    };
    if complete && word == "kubectl" {
        return Some(NEVER_KUBECTL);
    }
    if word.bytes().any(|b| b.is_ascii_uppercase()) {
        return Some(NEVER_CAPITAL);
    }
    word.starts_with('-').then_some(NEVER_FLAG)
}

/// `block[N]:` for each block rule that can only match a call that the gate refuses.
pub fn block_rule_warnings(block: &[String]) -> Vec<String> {
    block
        .iter()
        .enumerate()
        .filter_map(|(i, rule)| never_matches(rule).map(|text| format!("block[{i}]: {text}")))
        .collect()
}
