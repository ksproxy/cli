//! The kind itself (src/kinds/local/index.js).

use crate::scope::{
    REFUSED_OPTIONS, acting_programs, is_bare_program, listed_paths_problem, programs_of, programs_problem,
};
use ksp_base::allowlist::{self, Allow, AllowError, Decision, Mark, Refusal, Refused, Trace};
use ksp_base::checks::{Checked, InventoryError, absolute_path, check_allow, check_block, check_keys, check_review};
use ksp_base::local_folder::{
    LocalScope, Problem, clean_path, local_folder_problem, local_scope, looks_secret, paths_of, review_problem,
    session_protected, wildcard_problem, written_problem, written_values,
};
use ksp_base::traits::{
    Boxed, CheckCtx, Checkup, CommandCtx, Decided, Detail, ForCheckCtx, Kind, Names, OpenCtx, OpenFailed, Opened,
    RecordCtx, Spawn, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, block, exec, js, paths, spans, text};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;

const LOCAL_KEYS: [&str; 9] = [
    "name",
    "cwd",
    "description",
    "allow",
    "block",
    "review",
    "protect",
    "paths",
    "programs",
];
/// The kind `local`.
pub struct LocalKind;

const MAX_PROTECT: usize = 50;
const MAX_PROGRAMS: usize = 50;
const MAX_PROTECT_BYTES: usize = 512;
const MAX_NAMED: usize = 3;

const NAMES: Names = Names {
    key: "local",
    flag: Some("local"),
    label: "loc",
    word: "local",
    noun: "local target",
    count_noun: "folder(s)",
};

const TOOL: Tool = Tool {
    name: "local_exec",
    name_key: "target",
    detail_key: "command",
    detail: Detail::Text,
};

fn control(c: char) -> bool {
    c <= '\u{1f}' || c == '\u{7f}'
}

fn text_of<'a>(target: &'a Object, key: &str) -> &'a str {
    target.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The texts of a list, as `join` of JavaScript writes its items.
fn items(value: Option<&Value>) -> Vec<String> {
    let list = value.and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .map(|v| match v {
            Value::Null => String::new(),
            v => js::to_text(v),
        })
        .collect()
}

fn strings(value: Option<&Value>) -> Vec<String> {
    let list = value.and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn invalid(message: String) -> InventoryError {
    InventoryError(message)
}

/// The parts of one protect or paths entry, empty and "." parts dropped; `at` names the entry in the errors.
fn entry_parts<'a>(item: &'a Value, at: &str) -> Checked<Vec<&'a str>> {
    let item = item
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= MAX_PROTECT_BYTES && !s.chars().any(control));
    let Some(item) = item else {
        return Err(invalid(format!(
            "{at}: must be a path of 1 to {MAX_PROTECT_BYTES} bytes without control characters"
        )));
    };
    if item.starts_with('/') || item.starts_with('~') {
        return Err(invalid(format!(
            "{at}: must be relative to the folder, not an absolute path or one that starts with \"~\""
        )));
    }
    let parts: Vec<&str> = item
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if parts.contains(&"..") {
        return Err(invalid(format!("{at}: may not contain \"..\"")));
    }
    Ok(parts)
}

/// The list of a field that holds 1 to `max` items.
fn list_of(value: &Value, max: usize, message: impl FnOnce() -> String) -> Checked<&[Value]> {
    match value.as_array() {
        Some(list) if !list.is_empty() && list.len() <= max => Ok(list),
        _ => Err(invalid(message())),
    }
}

fn check_protect(entry: &Object, place: &str, out: &mut Object) -> Checked<()> {
    let Some(list) = entry.get("protect") else {
        return Ok(());
    };
    let list = list_of(list, MAX_PROTECT, || {
        format!("{place}: protect: must be a list of 1 to {MAX_PROTECT} paths inside the folder")
    })?;
    let mut clean: Vec<String> = Vec::new();
    for (j, item) in list.iter().enumerate() {
        let at = format!("{place}: protect[{j}]");
        let parts = entry_parts(item, &at)?;
        if parts.is_empty() {
            return Err(invalid(format!(
                "{at}: names the folder itself; list a file or folder inside it"
            )));
        }
        let path = parts.join("/");
        if clean.contains(&path) {
            return Err(invalid(format!("{at}: {path} is listed twice")));
        }
        clean.push(path);
    }
    out.insert("protect".into(), json!(clean));
    Ok(())
}

/// The paths a local target's commands may name: cleaned like protect, "." for the whole folder, and ** only as a
/// whole part.
fn check_paths(entry: &Object, place: &str, out: &mut Object) -> Checked<()> {
    let Some(list) = entry.get("paths") else {
        return Ok(());
    };
    let list = list_of(list, MAX_PROTECT, || {
        format!("{place}: paths: must be a list of 1 to {MAX_PROTECT} paths or patterns inside the folder")
    })?;
    let mut clean: Vec<String> = Vec::new();
    for (j, item) in list.iter().enumerate() {
        let at = format!("{place}: paths[{j}]");
        let parts = entry_parts(item, &at)?;
        if parts.iter().any(|part| part.contains("**") && *part != "**") {
            return Err(invalid(format!(
                "{at}: \"**\" must be a whole part, as in docs/**/*.md"
            )));
        }
        let path = if parts.is_empty() {
            ".".to_owned()
        } else {
            parts.join("/")
        };
        if clean.contains(&path) {
            return Err(invalid(format!("{at}: {path} is listed twice")));
        }
        clean.push(path);
    }
    out.insert("paths".into(), json!(clean));
    Ok(())
}

/// The programs that may run with any arguments inside paths: bare names without repeats, and only with paths.
fn check_programs(entry: &Object, place: &str, out: &mut Object) -> Checked<()> {
    let Some(list) = entry.get("programs") else {
        return Ok(());
    };
    let list = list_of(list, MAX_PROGRAMS, || {
        format!(
            "{place}: programs: must be a list of 1 to {MAX_PROGRAMS} program names, for example [\"cat\", \"grep\"]"
        )
    })?;
    for (j, item) in list.iter().enumerate() {
        let at = format!("{place}: programs[{j}]");
        let Some(name) = item.as_str().filter(|name| is_bare_program(name)) else {
            return Err(invalid(format!(
                "{at}: must be a bare program name: letters, digits and _ . + -, not starting with \"-\", and no \"/\""
            )));
        };
        if list.iter().take(j).any(|other| other == item) {
            return Err(invalid(format!("{at}: {name} is listed twice")));
        }
    }
    if !entry.contains_key("paths") {
        return Err(invalid(format!(
            "{place}: programs: needs \"paths\", the files and folders its commands may name"
        )));
    }
    out.insert("programs".into(), Value::Array(list.to_vec()));
    Ok(())
}

fn folder_problem(cwd: &str, env: &Env, protected: &[String]) -> Option<String> {
    let Ok(stat) = fs::metadata(cwd) else {
        return Some(format!("folder not found: {cwd}"));
    };
    if !stat.is_dir() {
        return Some(format!("not a directory: {cwd}"));
    }
    local_folder_problem(cwd, env, protected, paths::PLATFORM)
}

/// At most `MAX_NAMED` of the names, then "and N more".
fn named(names: &[String]) -> String {
    let shown = names.iter().take(MAX_NAMED).cloned().collect::<Vec<_>>().join(", ");
    match names.len().checked_sub(MAX_NAMED) {
        Some(more) if more > 0 => format!("{shown} and {more} more"),
        _ => shown,
    }
}

fn loose_secrets(target: &Object) -> Vec<String> {
    let Ok(folder) = fs::read_dir(text_of(target, "cwd")) else {
        return Vec::new();
    };
    let listed: Vec<String> = strings(target.get("protect"))
        .iter()
        .map(|entry| js::lower(entry))
        .collect();
    let mut names: Vec<String> = folder
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| looks_secret(name) && !listed.contains(&js::lower(name)))
        .collect();
    names.sort_by(|a, b| js::compare_units(a, b));
    names
}

/// The options refused for a listed program when no rule names them, and the programs that refuse an argument with ":".
fn refused_options_text() -> String {
    let options: Vec<String> = REFUSED_OPTIONS
        .iter()
        .filter_map(|rules| {
            let mut words: Vec<String> = rules.exact.iter().map(|w| (*w).to_owned()).collect();
            words.extend(rules.short.iter().map(|s| format!("-{s}")));
            words.extend(rules.long.iter().map(|w| (*w).to_owned()));
            (!words.is_empty()).then(|| format!("{} {}", rules.program, words.join(", ")))
        })
        .collect();
    let colon: Vec<&str> = REFUSED_OPTIONS
        .iter()
        .filter(|rules| rules.colon)
        .map(|rules| rules.program)
        .collect();
    let (last, others) = colon.split_last().unwrap_or((&"", &[]));
    format!(
        "{}. {} and {last} refuse every argument that holds `:`, which they can read as a remote archive (`HOST:FILE`)",
        options.join("; "),
        others.join(", ")
    )
}

/// The lines of AGENT.md for a target with paths: the limit on wildcards, then the programs list when it has one.
fn paths_notes(target: &Object) -> Vec<String> {
    let shown = items(target.get("paths")).join(", ");
    let mut lines = vec![format!(
        "- Every argument that a wildcard matches and that is a path (it contains `/`, starts with `.` or names an existing file or folder) must also lie inside one of these paths of the folder: {shown}."
    )];
    let listed = programs_of(target, paths_of(target).as_deref());
    if listed.is_empty() {
        return lines;
    }
    lines.push(format!(
        "- Besides the commands above, these programs may run with any flags and arguments: {}. Name the program exactly as listed, never as a path (`./run.sh`, `/bin/cat`). A command of these programs that a check refuses is never sent to a reviewer.",
        listed.join(", ")
    ));
    lines.push(format!(
        "- For these programs an argument is a path when it contains `/`, starts with `.` or names an existing file or folder of the target's folder; a part after `=`, `:`, `@`, `,`, `+` or `%` counts too. Every path must be a plain relative path (letters, digits and `_ . / -`), pass the checks above, and lie inside one of these paths of the folder: {shown}. A folder covers everything below it; `*` matches any characters inside one part of a path, names that start with a dot included, `**` any number of parts, and `.` the whole folder. Other words, such as a search word, are not checked."
    ));
    lines.push("- Give a path as its own word (`-o out/x`). The value after `=` of a long flag (`--output=out/x`) is checked as a path, and a value glued to a short flag (`-oout/x`) is checked whole, with every tail of the flag, so it is often refused. A word with a `/` is a path, so write a sed script with another separator (`s,a,b,`). Every word after `--` is checked whole and also as a flag would be, since `--` can be the value of the flag before it.".into());
    lines.push(format!(
        "- Unless a command above writes them out, these options are refused, also inside a group of short flags or shortened: {}. A sed script read from a file (`-f`, `--file`) is refused, and so is a sed script that uses the commands e, w, W, r or R or the s flags e or w.",
        refused_options_text()
    ));
    lines
}

/// The program a regex rule names at its start, with "\." read as ".", or None when it names none: the pattern
/// starts `^?`, then letters, digits, `_ / -` and `\.`, then a space or the end (`$` or not).
fn regex_program(rule: &str) -> Option<String> {
    let source = allowlist::regex_source(rule);
    let mut rest = source.strip_prefix('^').unwrap_or(source);
    let mut program = String::new();
    loop {
        let mut chars = rest.chars();
        match chars.next() {
            Some(c) if c.is_ascii_alphanumeric() || "_/-".contains(c) => program.push(c),
            Some('\\') if chars.next() == Some('.') => program.push('.'),
            _ => break,
        }
        rest = chars.as_str();
    }
    let ends = rest.starts_with(' ') || rest.is_empty() || rest == "$";
    (!program.is_empty() && ends).then_some(program)
}

fn usable_rule(rule: &str) -> bool {
    if allowlist::is_regex_rule(rule) {
        return regex_program(rule).is_some();
    }
    let first = js::split_space(js::trim(rule)).first().copied();
    first != Some("*") && first != Some("...")
}

/// A regex rule names its program. A word after it that the pattern writes out is checked as a path without the
/// secret names; every other word is checked as if a wildcard had matched it.
fn regex_problem(
    words: &[String],
    named: &[bool],
    rule: &str,
    target: &Object,
    scope: &mut LocalScope,
) -> Option<Problem> {
    let program = regex_program(rule).unwrap_or_default();
    if words.first() != Some(&program) {
        return Some(Problem {
            reason: format!("the command must start with {program}, the program this rule names"),
            short: "not the rule program".into(),
        });
    }
    let args = words.iter().enumerate().skip(1);
    let is_named = |i: usize| named.get(i) == Some(&true);
    let loose = args.clone().filter(|(i, _)| !is_named(*i)).map(|(_, w)| w.as_str());
    let written: Vec<String> = args.filter(|(i, _)| is_named(*i)).map(|(_, w)| w.clone()).collect();
    wildcard_problem(loose, target, scope).or_else(|| written_problem(&written, target, scope))
}

/// The values of a word that a regex rule writes out that paths judges: those of `written_values`, without the word
/// itself when it is a flag, since a flag is not a path.
fn written_path_values(word: &str) -> Vec<String> {
    let mut values = written_values(word);
    if word.starts_with('-') && !values.is_empty() {
        values.remove(0);
    }
    values
}

/// A problem of one rule with the words.
enum RuleProblem {
    /// A word that the rule does not name is not plain.
    Characters(Refusal),
    Check(Problem),
}

/// The problem of one listed rule with the words and one way of naming them: None when it allows them. With paths,
/// every word after the program that it does not name, and for a regex rule each value of a word that it names, must
/// also lie inside paths.
fn rule_problem(
    words: &[String],
    named: &[bool],
    rule: &str,
    target: &Object,
    scope: &mut LocalScope,
    paths: Option<&[String]>,
) -> Option<RuleProblem> {
    if let Some(characters) = allowlist::plain_words_refusal(words, named) {
        return Some(RuleProblem::Characters(characters));
    }
    let regex = allowlist::is_regex_rule(rule);
    let is_named = |i: usize| named.get(i) == Some(&true);
    let loose: Vec<String> = words
        .iter()
        .enumerate()
        .filter(|(i, _)| !is_named(*i))
        .map(|(_, w)| w.clone())
        .collect();
    let problem = if regex {
        regex_problem(words, named, rule, target, scope)
    } else {
        wildcard_problem(loose.iter().map(String::as_str), target, scope)
    };
    if let Some(problem) = problem {
        return Some(RuleProblem::Check(problem));
    }
    let checked: Vec<String> = if regex {
        words
            .iter()
            .enumerate()
            .skip(1)
            .flat_map(|(i, word)| {
                if is_named(i) {
                    written_path_values(word)
                } else {
                    vec![word.clone()]
                }
            })
            .collect()
    } else {
        loose
    };
    listed_paths_problem(&checked, paths, scope).map(RuleProblem::Check)
}

/// A refusal of this kind, which no reviewer is asked about.
fn refused(reason: impl Into<String>, short: impl Into<String>, trace: Option<Trace>) -> Decision {
    Decision::Refused(Refused {
        reason: reason.into(),
        short: short.into(),
        unmatched: false,
        blocked: false,
        needs: None,
        trace,
    })
}

/// On a target with programs, the refusal of a command that no rule allows and whose program is not listed names both.
fn unlisted(decision: Decision, program: &str, listed: &[String], usable: &Allow) -> Decision {
    match decision {
        Decision::Refused(mut r)
            if !listed.is_empty() && ["allowlist is empty", "not on allowlist"].contains(&r.short.as_str()) =>
        {
            r.reason = format!(
                "not on the allowlist for this target. Allowed: {}; the program {program} is not one of its programs: {}",
                allowlist::describe_allow(usable),
                listed.join(", ")
            );
            r.short = "not on allowlist".into();
            Decision::Refused(r)
        }
        other => other,
    }
}

/// The problems that the rules gave, of which one is shown.
#[derive(Default)]
struct Seen {
    first: Option<Problem>,
    /// The first that says more than "not a plain argument".
    preferred: Option<Problem>,
    characters: Option<Refusal>,
}

impl Seen {
    fn remember(&mut self, problem: Problem) {
        if problem.short != "not a plain argument" && self.preferred.is_none() {
            self.preferred = Some(copy(&problem));
        }
        self.first.get_or_insert(problem);
    }
}

fn copy(problem: &Problem) -> Problem {
    Problem {
        reason: problem.reason.clone(),
        short: problem.short.clone(),
    }
}

fn as_refusal(problem: &Problem) -> Refusal {
    Refusal::new(problem.reason.clone(), problem.short.clone())
}

impl LocalKind {
    /// `decide` for the system `platform`, as `decideLocal` of the JavaScript takes it: the calls that were recorded
    /// on one system are replayed for it on another.
    pub fn decide_on(&self, target: &Object, input: &Value, env: &Env, platform: &str) -> Decided {
        decide_local(target, input, env, platform)
    }
}

/// The order of the checks in here is the behaviour.
fn decide_local(target: &Object, input: &Value, env: &Env, platform: &str) -> Decided {
    let no_allow = || refused("this local target has no usable allowlist", "allowlist is empty", None);
    let Some(allow) = target.get("allow").and_then(Value::as_array) else {
        return no_allow().into();
    };
    let protected = strings(target.get("protected"));
    let cwd = text_of(target, "cwd");
    if local_folder_problem(cwd, env, &protected, platform).is_some() {
        let check = paths::check_command(env).unwrap_or_else(|_| "ksproxy check".into());
        return refused(
            format!(
                "this target's folder is not acceptable; ask the user to run \"{check} local {}\"",
                template(target, "name")
            ),
            "folder not allowed",
            None,
        )
        .into();
    }
    // The places in `allow` of the rules that can be used.
    let (places, rules): (Vec<usize>, Vec<String>) = allow
        .iter()
        .enumerate()
        .filter_map(|(i, rule)| Some((i, rule.as_str().filter(|r| usable_rule(r))?.to_owned())))
        .unzip();
    let usable = Allow::Rules(rules);
    let mut scope = match local_scope(target, env, platform) {
        Ok(scope) => scope,
        Err(why) => return refused(why, "folder not allowed", None).into(),
    };
    let paths = paths_of(target);
    let listed = programs_of(target, paths.as_deref());
    let tokens = match input
        .as_str()
        .ok_or_else(allowlist::not_text)
        .and_then(allowlist::split_command)
    {
        Ok(tokens) => tokens,
        Err(error) => return reader_refusal(error),
    };
    // The block list comes right after the words exist: a blocked command gets the block text, whatever else is wrong
    // with it.
    let rules_of_block = match block::read_block(target.get("block")) {
        Ok(rules) => rules,
        Err(why) => return refused(why, "blocked", None).into(),
    };
    if let Some(blocked) = block::block_refusal(&tokens, &rules_of_block) {
        return blocked.into();
    }
    // The checks of plain words for the whole command: a word that no rule allows by naming it must pass them.
    let plain = allowlist::plain_words_refusal(&tokens, &vec![false; tokens.len()]);
    let seen = RefCell::new(Seen::default());
    let ruled = {
        let scope = RefCell::new(&mut scope);
        // `decide_named` tries every way of naming of every rule, in order; each refusal is kept here. It calls this
        // once more without a rule when no rule allowed the words: the rest of this function decides then.
        allowlist::decide_named(&tokens, &usable, |words, named, rule| {
            let rule = rule?;
            let problem = rule_problem(words, named, rule, target, &mut scope.borrow_mut(), paths.as_deref())?;
            let mut seen = seen.borrow_mut();
            match problem {
                RuleProblem::Characters(refusal) => {
                    let out = copy_refusal(&refusal);
                    seen.characters.get_or_insert(refusal);
                    Some(out)
                }
                RuleProblem::Check(problem) => {
                    let out = as_refusal(&problem);
                    seen.remember(problem);
                    Some(out)
                }
            }
        })
    };
    let mut seen = seen.into_inner();
    // The trace of a refusal shown here: the marks of a refusal of characters, none for the checks of a rule, whose
    // words were filtered.
    let shown = |refusal: &Refusal| {
        let trace = allowlist::trace_when_marking(|| allowlist::refusal_trace(&tokens, refusal, None));
        refused(refusal.reason.clone(), refusal.short.clone(), trace)
    };
    if let Decision::Allowed { rule, mut trace } = ruled {
        // `decide_named` saw the usable rules: its index is turned back into the index of the rule in allow.
        if let Some(trace) = &mut trace {
            trace.at = trace.at.and_then(|at| places.get(at).copied());
        }
        return allowed(Decision::Allowed { rule, trace }, tokens);
    }
    // A command that is not plain goes no further. A rule that named its bad words shows its own refusal first.
    if let Some(plain) = plain {
        let check = seen.preferred.or(seen.first).map(|p| as_refusal(&p));
        return shown(&check.or(seen.characters).unwrap_or(plain)).into();
    }
    // The programs list comes after every rule, and only for a program word that it holds exactly.
    let program = tokens.first().cloned().unwrap_or_default();
    if listed.contains(&program) {
        let paths = paths.as_deref().unwrap_or_default();
        match programs_problem(&tokens, paths, target, &scope) {
            None => {
                let trace = allowlist::trace_when_marking(|| Trace::new("programs", None, Vec::<Mark>::new()));
                let rule = format!("programs: {program}");
                return allowed(Decision::Allowed { rule, trace }, tokens);
            }
            Some(problem) => seen.remember(problem),
        }
    }
    if let Some(problem) = seen.preferred.or(seen.first) {
        return shown(&as_refusal(&problem)).into();
    }
    if places.is_empty() && !allow.is_empty() {
        let trace = allowlist::trace_when_marking(|| Trace::new("none", None, Vec::new()));
        return refused("not on the allowlist for this target", "not on allowlist", trace).into();
    }
    let refusal = unlisted(allowlist::decide(&tokens, &usable), &program, &listed, &usable);
    let mut decided: Decided = refusal.into();
    if target.get("review") == Some(&Value::Bool(true)) {
        match review_problem(&tokens, target, &mut scope) {
            None => decided.argv = Some(tokens),
            Some(problem) => decided.not_reviewed = Some(problem.reason),
        }
    }
    decided
}

fn copy_refusal(refusal: &Refusal) -> Refusal {
    Refusal {
        reason: refusal.reason.clone(),
        short: refusal.short.clone(),
        needs: refusal.needs.clone(),
        at: refusal.at.clone(),
        character: refusal.character,
    }
}

fn allowed(ruled: Decision, argv: Vec<String>) -> Decided {
    let mut decided: Decided = ruled.into();
    decided.argv = Some(argv);
    decided
}

fn reader_refusal(error: AllowError) -> Decided {
    let trace = allowlist::trace_when_marking(|| allowlist::reader_trace(&error));
    refused(error.message, error.short, trace).into()
}

/// The text of a session target's block list for its notes, each item as `join` writes it.
fn blocked_line(target: &Object) -> Option<String> {
    let rules = items(target.get("block"));
    (!rules.is_empty()).then(|| {
        format!(
            "- Blocked commands: {} (refused whatever is allowed, and never sent to a reviewer)",
            block::describe_block(&rules)
        )
    })
}

/// The allow list of a session target for its notes and its count. An item of an edited session that is no text is
/// listed and counted too, as Node does.
fn allow_of(target: &Object) -> Allow {
    match target.get("allow") {
        Some(Value::Array(_)) => Allow::Rules(items(target.get("allow"))),
        value => Allow::read(value.unwrap_or(&Value::Null)).unwrap_or_else(|_| Allow::Rules(Vec::new())),
    }
}

/// A field inside a text, as a template of JavaScript writes it.
fn template(target: &Object, key: &str) -> String {
    target.get(key).map_or_else(|| "undefined".into(), js::to_text)
}

impl Kind for LocalKind {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn definition(&self) -> Value {
        json!({
            "name": "local_exec",
            "description": "Run one command on this machine in an open local target's folder. The command is checked against that target's allowlist; shell syntax is not accepted.",
            "inputSchema": {
                "type": "object",
                "required": ["target", "command"],
                "additionalProperties": false,
                "properties": {
                    "target": { "type": "string", "description": "Target name from list_targets" },
                    "command": { "type": "string", "description": "Command and arguments, separated by spaces" },
                    "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 600, "default": 60 },
                },
            },
        })
    }

    fn tool_bullet(&self) -> &'static str {
        "- `local_exec { target, command, timeout_seconds? }` - run one command on this machine in a target's folder."
    }

    fn cut_hint(&self) -> Option<&'static str> {
        Some("tail -n 200, head -n 200, grep -m 50 PATTERN, or wc -l first")
    }

    fn sample(&self) -> Vec<Object> {
        let entry = json!({
            "name": "infra",
            "cwd": "~/projects/infra",
            "description": "terraform repo",
            "allow": ["git status", "git log --oneline -n * ...", "terraform plan", "ls -l ..."],
        });
        entry.as_object().cloned().into_iter().collect()
    }

    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        check_keys(entry, &LOCAL_KEYS, place)?;
        let cwd = entry.get("cwd").unwrap_or(&Value::Null);
        let cwd = absolute_path(cwd, &format!("{place}: cwd"))?;
        // Absolute already, so this only tidies it.
        let cwd = js::path::resolve_in("/", &[&cwd]);
        let allow = check_allow(entry, place, false, true)?;
        // `check_allow` takes no "any" here, so these are the rules of the entry.
        let rules = strings(entry.get("allow"));
        let nameless = |rule: &&String| allowlist::is_regex_rule(rule) && regex_program(rule).is_none();
        if let Some(i) = rules.iter().position(|rule| nameless(&rule)) {
            return Err(invalid(format!(
                "{place}: allow[{i}]: a regex rule of a local target must start with the program name"
            )));
        }
        let block = check_block(entry, place)?;
        let mut target = Object::new();
        target.insert("kind".into(), "local".into());
        if let Some(name) = entry.get("name") {
            target.insert("name".into(), name.clone());
        }
        target.insert("cwd".into(), cwd.into());
        let description = entry.get("description").filter(|d| !d.is_null());
        target.insert("description".into(), description.cloned().unwrap_or_else(|| "".into()));
        target.insert("allow".into(), json!(rules));
        target.insert("block".into(), json!(block));
        target.extend(check_review(entry, place, ctx.reviewers, &allow, true)?);
        check_protect(entry, place, &mut target)?;
        check_paths(entry, place, &mut target)?;
        check_programs(entry, place, &mut target)?;
        Ok(target)
    }

    /// The warnings of the rules, then one line that names the programs of the list that can act as the owner.
    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        let allow = allow_of(target);
        let block = block::read_block(target.get("block")).unwrap_or_default();
        let (mut warnings, dead): (Vec<String>, Vec<String>) = block::block_warnings(&allow, &block)
            .into_iter()
            .partition(|warning| warning.starts_with("block["));
        let index = |warning: &String| {
            let number = warning.strip_prefix("allow[").and_then(|w| w.split(']').next());
            number.and_then(|n| n.parse::<usize>().ok())
        };
        let mut rest = allowlist::allow_warnings(&allow);
        rest.extend(dead);
        rest.sort_by_key(index);
        warnings.extend(rest);
        let acting = acting_programs(&strings(target.get("programs")));
        if !acting.is_empty() {
            warnings.push(format!(
                "programs that can act as you: {}; the agent can use them with your whole account",
                acting.join(", ")
            ));
        }
        Some(warnings)
    }

    /// The UP line counts the programs that run without a rule after the rules.
    fn count(&self, target: &Object, _: &Opened, _: Option<&[&Opened]>) -> Option<String> {
        let rules = match allow_of(target) {
            Allow::Rules(rules) => Some(rules.len()),
            Allow::Any => None,
        };
        let rules = allowlist::count_rules(rules);
        let Some(programs) = target.get("programs").and_then(Value::as_array) else {
            return Some(rules);
        };
        let noun = if programs.len() == 1 { "program" } else { "programs" };
        Some(format!("{rules}, {} {noun}", programs.len()))
    }

    fn opening_message(&self, target: &Object, _: Option<&str>) -> String {
        text_of(target, "cwd").into()
    }

    /// Nothing is held open, so there is no close and the check runs at once, without waiting. A problem of the
    /// secret files means that another inventory file could not be read: the files it names are not known, so no folder
    /// opens.
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        Box::pin(async move {
            let failed = |error: String| OpenFailed {
                error,
                gave_secret: None,
            };
            if let Some(problem) = ctx.secret_files_problem.filter(|p| !p.is_empty()) {
                return Err(failed(problem.into()));
            }
            if let Some(problem) = folder_problem(text_of(target, "cwd"), ctx.env, ctx.secret_files) {
                return Err(failed(problem));
            }
            let mut notes = Vec::new();
            if target.contains_key("programs") {
                notes.push(format!(
                    "programs {} may run with any arguments inside {}",
                    items(target.get("programs")).join(", "),
                    items(target.get("paths")).join(", ")
                ));
            }
            let loose = loose_secrets(target);
            if !loose.is_empty() {
                notes.push(format!(
                    "holds {}: list them in \"protect\" to also refuse commands given the whole folder",
                    named(&loose)
                ));
            }
            Ok(Opened {
                target: target.clone(),
                extras: Object::new(),
                held: None,
                warn: None,
                notes,
                unused_secrets: Vec::new(),
                tunnel: None,
            })
        })
    }

    /// The check of `ksproxy doctor`: the folder checks of open, again. The list of other files' secrets is not known
    /// here.
    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        Box::pin(async move {
            let problem = folder_problem(text_of(&ctx.opened.target, "cwd"), ctx.env, &[]);
            let detail = match &problem {
                None => "folder checks passed".into(),
                // Each run of control characters is one space.
                Some(problem) => {
                    let mut clean = String::new();
                    let mut run = false;
                    for c in problem.chars() {
                        if !control(c) {
                            clean.push(c);
                        } else if !run {
                            clean.push(' ');
                        }
                        run = control(c);
                    }
                    text::clip(&clean, 300)
                }
            };
            Checkup {
                ok: problem.is_none(),
                detail,
                way_out: None,
            }
        })
    }

    /// `path` is cleaned over every selected local folder, the skipped ones included.
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        let target = &opened.target;
        let mut record = Object::new();
        record.insert("kind".into(), "local".into());
        let mut copy = |to: &str, value: Option<&Value>| {
            if let Some(value) = value {
                record.insert(to.into(), value.clone());
            }
        };
        copy("name", target.get("name"));
        copy("description", target.get("description"));
        copy("allow", target.get("allow"));
        let blocked = target.get("block").and_then(Value::as_array);
        copy(
            "block",
            target.get("block").filter(|_| blocked.is_some_and(|b| !b.is_empty())),
        );
        copy("cwd", target.get("cwd"));
        let folders: Vec<String> = ctx.selected.iter().map(|t| text_of(t, "cwd").to_owned()).collect();
        let path = ctx.env.get("PATH").map_or("", String::as_str);
        record.insert("path".into(), clean_path(path, &folders, paths::PLATFORM).into());
        // It fails only without a home folder, and then `open` has failed before. Should it ever fail here, every
        // call is refused: the folder lies inside a protected "/".
        let protected = session_protected(ctx.secret_files, ctx.env).unwrap_or_else(|_| vec!["/".into()]);
        record.insert("protected".into(), json!(protected));
        record.insert("state".into(), "up".into());
        let mut copy = |to: &str, value: Option<&Value>| {
            if let Some(value) = value {
                record.insert(to.into(), value.clone());
            }
        };
        if ctx.reviewed {
            copy("review", Some(&Value::Bool(true)));
        }
        copy("protect", target.get("protect"));
        copy("paths", target.get("paths"));
        copy("listedPrograms", target.get("programs"));
        if ctx.reviewed {
            copy("programs", target.get("review").and_then(|r| r.get("programs")));
        }
        record
    }

    fn down_message(&self, _: &Object, _: &str, _: &Opened) -> String {
        "folder is gone".into()
    }

    fn back_message(&self) -> &'static str {
        "folder is back"
    }

    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        self.decide_on(target, input, env, paths::PLATFORM)
    }

    fn has_word_places(&self) -> bool {
        true
    }

    fn word_places(&self, input: &Value) -> Option<spans::Places> {
        input.as_str().map(spans::command_places)
    }

    fn review_server_check(&self, entry: &Object, subject: &Object) -> bool {
        let programs = entry.get("review").and_then(|r| r.get("programs"));
        let first = subject.get("argv").and_then(|a| a.get(0));
        let programs = programs.and_then(Value::as_array);
        first.is_some_and(|first| programs.is_some_and(|p| p.contains(first)))
    }

    fn command(&self, session_target: &Object, decided: &Decided, ctx: &CommandCtx<'_>) -> Result<Spawn, String> {
        let argv = decided.argv.as_deref().and_then(<[String]>::split_first);
        let Some((program, args)) = argv else {
            return Err("no command to run".into());
        };
        // Without a folder the program would run where ksproxy runs.
        let cwd = text_of(session_target, "cwd");
        if cwd.is_empty() {
            return Err("no folder to run in".into());
        }
        let targets = ctx.session.get("targets").and_then(Value::as_array);
        let folders: Vec<String> = targets
            .into_iter()
            .flatten()
            .filter(|t| t.get("kind").and_then(Value::as_str) == Some("local"))
            .filter_map(|t| t.get("cwd").and_then(Value::as_str))
            .map(str::to_owned)
            .collect();
        let path = text_of(session_target, "path");
        let mut extra = Env::new();
        extra.insert("PATH".into(), clean_path(path, &folders, paths::PLATFORM));
        Ok(Spawn {
            program: program.clone(),
            args: args.to_vec(),
            env: exec::minimal_env(ctx.env, &extra, false),
            cwd: Some(cwd.into()),
            input: None,
        })
    }

    fn state<'a>(&'a self, session_target: &'a Object, _: &'a Env) -> Boxed<'a, String> {
        Box::pin(async move {
            let folder = fs::metadata(text_of(session_target, "cwd"));
            let up = folder.is_ok_and(|stat| stat.is_dir());
            (if up { "up" } else { "down" }).into()
        })
    }

    fn scrub_dirs(&self, session_targets: &[Object]) -> Vec<(String, String)> {
        session_targets
            .iter()
            .flat_map(|target| {
                let cwd = text_of(target, "cwd");
                let resolved = js::path::resolve(&[cwd]).unwrap_or_else(|_| cwd.into());
                [(cwd.into(), "<folder>".into()), (resolved, "<folder>".into())]
            })
            .collect()
    }

    fn for_check(&self, target: &Object, ctx: &ForCheckCtx<'_>) -> Result<Object, String> {
        if let Some(problem) = ctx.secret_files_problem.filter(|p| !p.is_empty()) {
            return Err(problem.into());
        }
        let cwd = text_of(target, "cwd");
        if let Some(problem) = local_folder_problem(cwd, ctx.env, ctx.secret_files, paths::PLATFORM) {
            return Err(problem);
        }
        // The session names the programs list listedPrograms, since its programs are those the reviewer may approve.
        let mut checked = target.clone();
        let programs = checked.shift_remove("programs");
        checked.insert("protected".into(), json!(ctx.secret_files));
        if let Some(programs) = programs {
            checked.insert("listedPrograms".into(), programs);
        }
        let review = target.get("review").filter(|r| js::is_truthy(r));
        if let Some(review) = review {
            checked.insert("review".into(), true.into());
            if let Some(programs) = review.get("programs") {
                checked.insert("programs".into(), programs.clone());
            }
        }
        Ok(checked)
    }

    fn agent_section(&self, session_target: &Object) -> String {
        let target = session_target;
        let name = template(target, "name");
        let description = target.get("description").filter(|d| js::is_truthy(d));
        let description = description.map_or_else(String::new, |d| format!(" - {}", js::to_text(d)));
        let mut lines = vec![
            format!("### Local folder `{name}`{description}"),
            String::new(),
            format!("- Tool: `local_exec` with `target: \"{name}\"`"),
            format!("- Allowed commands: {}", allowlist::describe_allow(&allow_of(target))),
        ];
        lines.extend(blocked_line(target));
        lines.extend([
            "- Files that usually hold secrets (such as .env and key files) are refused unless an allowed command above names the file exactly. Paths the user protected are refused unless an allowed command above that is not a `regex(...)` rule names the path exactly. Do not look for another way to read them.",
            "- A command is plain words only: letters, digits and `_ @ % + = : , . / -`. No quotes, pipes, redirects, variables or other shell syntax; no shell runs it. Only a word that an allowed command above writes out, at that place, may hold other characters, and it is passed to the program as it is.",
            "- `*` in a rule matches exactly one plain argument and `...` any number of them: a name or relative path made of letters, digits and `_ . / -`, not starting with `-`. A wildcard never matches a flag (`-n`, `--oneline`, `--flag=value`); flags and anything else are refused unless the user wrote them into a rule literally. A word that a `regex(...)` rule writes out may be a flag, hold other characters or name a file that usually holds secrets, but the word and each value it carries (each part between `= : @ , + %`, the text after each of them, and the tails of a short flag such as `-ofile`) may not start with `~` and must still pass the checks of the next lines; every other word that it matches is checked as a wildcard word.",
            "- Every plain argument is resolved with links followed and must stay inside the target's folder; `..`, links that lead out and links that cannot be resolved are refused.",
            "- The first word of a command is the program, named by the rules. ksproxy's own files are refused unless an allowed command above that is not a `regex(...)` rule names that very path. An argument longer than 512 bytes is refused.",
            "- A bare program name is found through the user's absolute PATH entries only; a file in this folder is never found by name, so a rule that runs one names it with its path (for example `./run.sh`).",
        ].map(str::to_owned));
        let state = target.get("state");
        if state.and_then(Value::as_str) != Some("up") {
            let state = state.map_or_else(|| "undefined".into(), js::to_text);
            lines.push(format!(
                "- The folder is not available (`{state}`): calls may fail until the user fixes it."
            ));
        }
        let paths = target.get("paths").filter(|p| p.is_array());
        if paths.is_some() {
            lines.extend(paths_notes(target));
        }
        if target.get("review") == Some(&Value::Bool(true)) {
            let inside = paths.map_or_else(String::new, |_| {
                format!(
                    " Every path of a reviewed command must also lie inside these paths of the folder: {}.",
                    items(paths).join(", ")
                )
            });
            lines.push(format!(
                "- A command that is not on this list is reviewed before it runs and may be refused. Only these programs can be reviewed: {}. Flags must be simple (`-x`, `--word`), with any value as a separate argument.{inside}",
                items(target.get("programs")).join(", ")
            ));
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests;
