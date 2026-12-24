//! The custom command kind (src/kinds/command/index.js): one client program the user names, run by ksproxy start
//! through the command engine with the secrets of its env in the child's environment and the agent's words after the
//! fixed arguments.

use ksp_base::allowlist::{
    Allow, AllowError, Decision, LOOKAROUNDS, Refusal, allow_warnings, decide_named_with, describe_allow,
    is_regex_rule, match_named, not_text, plain_words_refusal, reader_trace, regex_source, split_command,
    trace_when_marking, with_at, written_in_pattern,
};
use ksp_base::block::{block_refusal, block_warnings, describe_block, read_block};
use ksp_base::block_words::{never_blocks_text, rule_words};
use ksp_base::checks::{self, Checked, InventoryError, LOADER_PREFIXES};
use ksp_base::command::{Client, WORK_FOLDER, resolve_program, run_client};
use ksp_base::file_limits::{LimitsChecker, Reach};
use ksp_base::http::auth::trimmed_forms;
use ksp_base::spans::{Places, command_places};
use ksp_base::text::clip;
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Checkup, Decided, Detail, ForCheckCtx, Kind, Names, OpenCtx, OpenFailed, Opened,
    Performed, ProbeEvery, RecordCtx, Secrets, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, js, paths, shared};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

mod own;
mod ping;

const COMMAND_KEYS: [&str; 10] = [
    "name",
    "program",
    "args",
    "env",
    "description",
    "allow",
    "block",
    "review",
    "ping",
    "pingEvery",
];
const MAX_ARGS: usize = 50;
const MAX_ARG_BYTES: usize = 1024;
const MAX_ENV: usize = 50;
const MAX_VALUE_BYTES: usize = 4096;

pub const PLAIN_WORDS: &str = "A command is plain words only: letters, digits and `_ @ % + = : , . / -`, and the first word does not start with `-`. A word that a rule writes out may hold other characters, but not a control character. No quotes, pipes, redirects, variables or other shell syntax; no shell runs it.";

const REFUSED_EXACT: &[&str] = &[
    "BASH_ENV",
    "ENV",
    "SHELLOPTS",
    "BASHOPTS",
    "PS4",
    "IFS",
    "CDPATH",
    "ZDOTDIR",
    "PERL5LIB",
    "PERL5OPT",
    "PERLLIB",
    "RUBYLIB",
    "RUBYOPT",
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "JAVA_HOME",
    "MAVEN_OPTS",
    "CLASSPATH",
    "PHPRC",
    "PHP_INI_SCAN_DIR",
    "DOTNET_STARTUP_HOOKS",
    "GCONV_PATH",
    "GLIBC_TUNABLES",
    "OPENSSL_CONF",
    "OPENSSL_MODULES",
    "OPENSSL_ENGINES",
    "ODBCSYSINI",
    "EDITOR",
    "VISUAL",
    "PAGER",
    "BROWSER",
    "LESSOPEN",
    "LESSCLOSE",
    "KUBECTL_EXTERNAL_DIFF",
    "HELM_PLUGINS",
    "CLOUDSDK_PYTHON",
    "PSQLRC",
    "DOCKER_CONFIG",
    "PROMPT_COMMAND",
    "MANPAGER",
    "PERL5DB",
    "PERL5SHELL",
    "JAVA_OPTS",
    "GOFLAGS",
    "RUSTC_WRAPPER",
    "RUSTC_WORKSPACE_WRAPPER",
    "R_PROFILE",
    "R_PROFILE_USER",
    "R_ENVIRON",
    "R_ENVIRON_USER",
    "TERMINFO",
    "TERMINFO_DIRS",
    "TERMCAP",
    "HOSTALIASES",
    "LOCPATH",
    "NLSPATH",
    "INPUTRC",
    "LESSKEY",
    "TCLLIBPATH",
    "PGSERVICEFILE",
    "SSLKEYLOGFILE",
    "LIBMYSQL_PLUGINS",
    "LIBMYSQL_PLUGIN_DIR",
    "MYSQL_HOME",
    "PGSYSCONFDIR",
    "HGRCPATH",
    "ERL_AFLAGS",
    "ERL_FLAGS",
    "ERL_ZFLAGS",
    "TF_PLUGIN_CACHE_DIR",
    "HELM_DATA_HOME",
    "JULIA_LOAD_PATH",
    "JULIA_DEPOT_PATH",
    "LESS",
    "GOTOOLCHAIN",
    "CC",
    "RUSTC",
    "CURL_HOME",
    "WGETRC",
    "PGPASSFILE",
    "KRB5_CONFIG",
    "GNUPGHOME",
    "BOTO_CONFIG",
    "CLOUDSDK_CONFIG",
    "HELM_CONFIG_HOME",
];
const REFUSED_PREFIXES: [&str; 7] = ["PYTHON", "BASH_FUNC_", "GEM_", "BUNDLE_", "LUA_", "TF_CLI_ARGS", "GIT_"];
const REFUSED_SUFFIXES: [&str; 6] = [
    "_EDITOR",
    "_PAGER",
    "_BROWSER",
    "_ASKPASS",
    "_CONFIG_FILE",
    "_CREDENTIALS_FILE",
];

static NAMES: Names = Names {
    key: "command",
    flag: Some("command"),
    label: "cmd",
    word: "command",
    noun: "command target",
    count_noun: "command target(s)",
};

static TOOL: Tool = Tool {
    name: "command_exec",
    name_key: "target",
    detail_key: "command",
    detail: Detail::Text,
};

/// Whether a name makes a program run other code, another file or another program (compared in capitals).
pub fn refused_name(name: &str) -> bool {
    let upper = js::upper(name);
    REFUSED_EXACT.contains(&upper.as_str())
        || REFUSED_PREFIXES.iter().any(|p| upper.starts_with(p))
        || REFUSED_SUFFIXES.iter().any(|s| upper.ends_with(s))
}

fn switches_off_pager(name: &str, value: &str) -> bool {
    let upper = js::upper(name);
    value.is_empty() && (upper == "PAGER" || upper.ends_with("_PAGER"))
}

fn control(text: &str) -> bool {
    text.contains(|c: char| c.is_control())
}

/// A leading ~/ is the user's home; any other text is kept as written.
fn with_home(text: &str) -> Checked<String> {
    if text.starts_with("~/") {
        return paths::expand_home(text).map_err(InventoryError);
    }
    Ok(text.to_owned())
}

/// The fixed arguments: the user's text, passed as written after a leading ~/ is expanded.
fn check_args(value: Option<&Value>, place: &str) -> Checked<Vec<String>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let fits = |arg: &Value| arg.as_str().is_some_and(|a| a.len() <= MAX_ARG_BYTES && !control(a));
    let list = value
        .as_array()
        .filter(|list| list.len() <= MAX_ARGS && list.iter().all(fits));
    let Some(list) = list else {
        return Err(InventoryError(format!(
            "{place}: args: must be a list of at most {MAX_ARGS} strings, each at most {MAX_ARG_BYTES} bytes and without control characters"
        )));
    };
    list.iter().filter_map(Value::as_str).map(with_home).collect()
}

fn is_variable(name: &str) -> bool {
    name.len() <= 128
        && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn env_place(name: &str) -> String {
    format!("env[{}]", js::stringify(&clip(name, 64).into()))
}

/// The child's variables: each name maps to a text, kept apart in plainEnv, or to the variable of ksproxy start that
/// holds its secret, {"fromEnv": NAME}, kept in env.
fn check_env(value: Option<&Value>, place: &str) -> Checked<(Object, Object)> {
    let (mut env, mut plain) = (Object::new(), Object::new());
    let Some(value) = value else {
        return Ok((env, plain));
    };
    let Some(object) = value.as_object().filter(|o| o.len() <= MAX_ENV) else {
        return Err(InventoryError(format!(
            "{place}: env: must be an object of at most {MAX_ENV} variables, each a text or {{ \"from\": \"secret\", \"key\": NAME }}"
        )));
    };
    let mut seen = Vec::new();
    for (name, source) in object {
        let at = format!("{place}: {}", env_place(name));
        let fail = |what: String| Err(InventoryError(format!("{at}: {what}")));
        if !is_variable(name) {
            return fail(
                "must be the name of an environment variable: letters, digits and \"_\", not starting with a digit"
                    .into(),
            );
        }
        let upper = js::upper(name);
        if seen.contains(&upper) {
            return fail("another variable has the same name in other letter case".into());
        }
        if upper.starts_with("KSPROXY_") || checks::is_session_variable(&upper) {
            return fail(format!(
                "{name} is a variable the session needs or one of ksproxy's own; name another variable"
            ));
        }
        if LOADER_PREFIXES.iter().any(|prefix| upper.starts_with(prefix)) {
            return fail(format!("{name} changes how programs are loaded; name another variable"));
        }
        seen.push(upper);
        // JavaScript sets the prototype of an object for this name, not a field of it: it is checked and then gone.
        let kept = name != "__proto__";
        if let Some(text) = source.as_str() {
            if text.len() > MAX_VALUE_BYTES || control(text) {
                return fail(format!(
                    "a text value is at most {MAX_VALUE_BYTES} bytes, without control characters"
                ));
            }
            if refused_name(name) && !switches_off_pager(name, text) {
                return fail(format!(
                    "{name} makes a program run other code, another file or another program; name another variable"
                ));
            }
            if checks::is_strong_secret(name, text) {
                return fail(
                    "looks like a secret; remember it with ksproxy secrets set NAME and write { \"from\": \"secret\", \"key\": NAME }"
                        .into(),
                );
            }
            if kept {
                plain.insert(name.clone(), source.clone());
            }
        } else {
            let from = source
                .as_object()
                .filter(|o| o.len() == 1)
                .and_then(|o| o.get("fromEnv"));
            let Some(from) = from else {
                return fail("must be a text or { \"from\": \"secret\", \"key\": NAME }".into());
            };
            let variable = checks::check_secret_variable(from, &format!("{at}.fromEnv"), "the secret")?;
            if kept {
                env.insert(name.clone(), variable.into());
            }
        }
    }
    Ok((env, plain))
}

fn object_of<'a>(target: &'a Object, key: &str) -> Option<&'a Object> {
    target.get(key).and_then(Value::as_object)
}

/// Whether a pattern holds a lookaround: (?= (?! (?<= or (?<! outside an escape and outside a character class.
pub fn has_lookaround(source: &str) -> bool {
    let mut chars = source.char_indices();
    let mut in_class = false;
    while let Some((at, c)) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if in_class {
            in_class = c != ']';
        } else if c == '[' {
            in_class = true;
        } else if source
            .get(at..)
            .is_some_and(|rest| LOOKAROUNDS.iter().any(|open| rest.starts_with(open)))
        {
            return true;
        }
    }
    false
}

/// A flag written inside a lookaround would count as written by the pattern, so such a rule is refused here.
fn check_command_allow(entry: &Object, place: &str, key: &str) -> Checked<Vec<String>> {
    if entry.get("allow").and_then(Value::as_str) == Some("any") {
        return Err(InventoryError(format!(
            "{place}: allow: \"any\" is not supported for {key} targets; list the commands"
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
                "{place}: allow[{i}]: a regex rule of a {key} target may not use a lookaround, (?= (?! (?<= or (?<!, because ksproxy could not tell which options the rule allows"
            )));
        }
    }
    Ok(rules)
}

/// What one rule names of the words by its way number `way`. A way of `match_named` counts when every word that starts
/// with "-" is named by it or, for a regex rule, written whole in the pattern; way N is the N-th way that counts. A
/// wildcard never takes a flag.
pub fn match_named_flags(words: &[String], rule: &str, way: usize) -> Option<Vec<bool>> {
    let source = is_regex_rule(rule).then(|| regex_source(rule));
    let written = |word: &str| source.is_some_and(|source| written_in_pattern(word, source));
    let counts = |named: &Vec<bool>| {
        let mut each = words.iter().enumerate();
        each.all(|(i, word)| !word.starts_with('-') || named.get(i) == Some(&true) || written(word))
    };
    (0..).map_while(|k| match_named(words, rule, k)).filter(counts).nth(way)
}

/// Whether `args.includes(word)` of JavaScript holds for the fixed arguments as the target holds them, or the text of
/// the error that it throws.
fn repeats(args: Option<&Value>, word: &str) -> Result<bool, &'static str> {
    match args {
        Some(Value::Array(list)) => Ok(list.iter().any(|a| a.as_str() == Some(word))),
        Some(Value::String(text)) => Ok(text.contains(word)),
        None => Err("Cannot read properties of undefined (reading 'includes')"),
        Some(Value::Null) => Err("Cannot read properties of null (reading 'includes')"),
        Some(_) => Err("target.args.includes is not a function"),
    }
}

/// The first word that reaches what no word may and that no rule writes out. `seen` keeps the answers, since each rule
/// asks again.
fn state_refusal(
    words: &[String],
    named: &[bool],
    reach: &mut LimitsChecker,
    seen: &mut HashMap<String, Option<Reach>>,
) -> Option<Refusal> {
    for (at, word) in words.iter().enumerate() {
        if named.get(at) == Some(&true) {
            continue;
        }
        let reached = *seen.entry(word.clone()).or_insert_with(|| reach.check(word));
        let (reason, short) = match reached {
            None => continue,
            Some(Reach::System) => (
                format!(
                    "\"{word}\" has a part in /proc, /dev/fd or /sys, which is refused: no rule of this target writes it"
                ),
                "system path",
            ),
            Some(Reach::State) => (
                format!(
                    "\"{word}\" is a path into ksproxy's own files, or to a folder that holds them, which are off limits: no rule of this target writes it"
                ),
                "ksproxy files",
            ),
            Some(Reach::Many) => ("too many paths in one word to check".to_owned(), "too many paths"),
        };
        return Some(with_at(Refusal::new(reason, short), vec![at], None));
    }
    None
}

/// A call that is refused with the text of an error.
fn thrown(message: String) -> Decided {
    Decided::from(AllowError::new(message.clone(), message))
}

fn decide_command(target: &Object, input: &Value, env: &Env) -> Decided {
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
    // The block list comes right after the words exist: a blocked command gets the block text, whatever else is wrong.
    let block = match read_block(target.get("block")) {
        Ok(block) => block,
        Err(error) => return thrown(error),
    };
    if let Some(blocked) = block_refusal(&words, &block) {
        return blocked.into();
    }
    // The folder of its own that the program runs in: a word without ".." names a file of it, which is empty.
    let reach = paths::state_dir(env).and_then(|state| {
        let from = js::path::join(&[&state, WORK_FOLDER, "call"]);
        LimitsChecker::new(&from, env, false, true)
    });
    let reach = match reach {
        Ok(reach) => RefCell::new((reach, HashMap::new())),
        Err(error) => return thrown(error),
    };
    let allow = match Allow::read(target.get("allow").unwrap_or(&Value::Null)) {
        Ok(allow) => allow,
        Err(error) => return thrown(error),
    };
    let failed = Cell::new(None);
    let check = |args: &[String], named: &[bool], _: Option<&str>| {
        if let Some(refusal) = plain_words_refusal(args, named) {
            return Some(refusal);
        }
        for (at, word) in args.iter().enumerate() {
            if named.get(at) == Some(&true) || !word.starts_with('-') {
                continue;
            }
            match repeats(target.get("args"), word) {
                Ok(false) => {}
                Ok(true) => {
                    let reason = format!(
                        "\"{word}\" repeats an option the user fixed for this target: no rule of this target names it"
                    );
                    let refusal = Refusal::new(reason, "repeats a fixed option");
                    return Some(with_at(refusal, vec![at], None));
                }
                Err(error) => {
                    failed.set(Some(error));
                    return Some(Refusal::new(error, error));
                }
            }
        }
        let (reach, seen) = &mut *reach.borrow_mut();
        state_refusal(args, named, reach, seen)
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

/// The value of a field as a template string writes it.
fn shown(target: &Object, key: &str) -> String {
    target.get(key).map_or_else(|| "undefined".to_owned(), js::to_text)
}

fn env_text(env: Option<&Object>) -> String {
    let names: Vec<String> = env
        .into_iter()
        .flatten()
        .map(|(child, source)| {
            let source = js::to_text(source);
            if *child == source {
                child.clone()
            } else {
                format!("{child} from {source}")
            }
        })
        .collect();
    if names.is_empty() {
        return "no secrets".to_owned();
    }
    format!("secrets {}", names.join(", "))
}

fn rules_of(target: &Object, key: &str) -> Vec<String> {
    let list = target.get(key).and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The warnings of the block rules that surely never match, or that start with the program name: the words of a command
/// come after the program and its fixed arguments. A rule of allow that starts with the same word shows that the
/// program takes it as a word of its own, so then there is no warning.
fn never_blocks(program: &str, allow: &[String], block: &[String]) -> Vec<String> {
    let name = js::path::basename(program, None);
    let written: Vec<&str> = allow
        .iter()
        .filter(|rule| !is_regex_rule(rule))
        .filter_map(|rule| rule_words(rule).first().copied())
        .collect();
    block
        .iter()
        .enumerate()
        .filter_map(|(i, rule)| {
            let first = rule_words(rule).first().copied().unwrap_or_default();
            let text = never_blocks_text(rule).or_else(|| {
                let named = !is_regex_rule(rule)
                    && (first == program || first == name)
                    && !written.contains(&first);
                named.then(|| {
                    format!(
                        "the first word of this rule is \"{first}\", the name of the program: the words of a command come after the program and its fixed arguments, so this rule only sees a command whose first word is \"{first}\""
                    )
                })
            })?;
            Some(format!("block[{i}]: {text}"))
        })
        .collect()
}

/// The index in `block[index]: ...`.
fn index_of(warning: &str) -> usize {
    let inside = warning.split_once('[').map_or("", |(_, rest)| rest);
    let number = inside.split_once(']').map_or("", |(number, _)| number);
    number.parse().unwrap_or(0)
}

/// The secrets under the names of the child, and the plain values of the opened target.
fn child_env(target: &Object, opened: &Opened, secrets: &Env) -> Env {
    let mut child = Env::new();
    for (name, value) in object_of(&opened.target, "plainEnv").into_iter().flatten() {
        child.insert(name.clone(), js::to_text(value));
    }
    for (name, source) in object_of(target, "env").into_iter().flatten() {
        // A secret that is not there leaves the variable out, also one of plainEnv under that name.
        match secrets.get(&js::to_text(source)) {
            Some(value) => child.insert(name.clone(), value.clone()),
            None => child.remove(name),
        };
    }
    child
}

async fn run(target: &Object, words: &[String], ctx: CallCtx<'_>) -> Result<Performed, String> {
    let program = target
        .get("program")
        .and_then(Value::as_str)
        .ok_or("the target names no program")?;
    let args = target
        .get("args")
        .and_then(Value::as_array)
        .ok_or("the target has no arguments")?;
    let args: Vec<String> = args.iter().map(js::to_text).collect();
    let child = child_env(target, ctx.opened, ctx.secrets);
    // A program cannot be given such a value, and would start without the variable: Node starts nothing then. The text
    // never holds the value, which may be a secret.
    if child.values().any(|value| value.contains('\0')) {
        return Ok(Performed {
            stderr: "could not start the program: a variable of the program holds a byte 0".to_owned(),
            ..Performed::default()
        });
    }
    let output = run_client(Client {
        program,
        fixed_args: &args,
        words,
        env: ctx.env,
        child_env: &child,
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

fn program_of(target: &Object) -> &str {
    target.get("program").and_then(Value::as_str).unwrap_or_default()
}

/// `validate` of the command kind under the key `key`: that of command, or of a kind of the owner.
fn validate_as(key: &str, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
    checks::check_keys(entry, &COMMAND_KEYS, place)?;
    let program = checks::check_program(entry.get("program").unwrap_or(&Value::Null), place)?;
    let args = check_args(entry.get("args"), place)?;
    let (env, plain) = check_env(entry.get("env"), place)?;
    let allow = check_command_allow(entry, place, key)?;
    let block = checks::check_block(entry, place)?;
    let description = entry.get("description").filter(|d| !d.is_null()).cloned();
    let mut target = Object::new();
    let mut put = |key: &str, value: Value| target.insert(key.to_owned(), value);
    put("kind", key.into());
    put("name", entry.get("name").cloned().unwrap_or(Value::Null));
    put("program", program.into());
    put("args", args.into());
    put("env", env.into());
    put("plainEnv", plain.into());
    put("description", description.unwrap_or_else(|| "".into()));
    put("allow", allow.clone().into());
    put("block", block.into());
    target.extend(ping::check(entry, place)?);
    let allow = Allow::Rules(allow);
    target.extend(checks::check_review(entry, place, ctx.reviewers, &allow, false)?);
    Ok(target)
}

/// The custom command kind.
#[derive(Debug, Clone, Copy, Default)]
pub struct CommandKind;

impl Kind for CommandKind {
    fn names(&self) -> &'static Names {
        &NAMES
    }

    fn tool(&self) -> &'static Tool {
        &TOOL
    }

    fn definition(&self) -> Value {
        json!({
            "name": "command_exec",
            "description": "Run one command of a command target the user opened. The user fixed the program and its first arguments; give the words that follow, separated by spaces. Each command is checked against the target's allowlist and logged; shell syntax is not accepted.",
            "inputSchema": {
                "type": "object",
                "required": ["target", "command"],
                "additionalProperties": false,
                "properties": {
                    "target": { "type": "string", "description": "Target name from list_targets" },
                    "command": { "type": "string", "description": "The words after the fixed program and arguments, separated by spaces" },
                    "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 600, "default": 60 },
                },
            },
        })
    }

    fn tool_bullet(&self) -> &'static str {
        "- `command_exec { target, command, timeout_seconds? }` - run one allowlisted command of a command target."
    }

    fn sample(&self) -> Vec<Object> {
        let sample = json!({
            "name": "disk-report",
            "program": "/usr/local/bin/report",
            "args": ["--format", "text"],
            "env": { "REPORT_TOKEN": { "fromEnv": "REPORT_TOKEN" } },
            "description": "disk usage report",
            "allow": ["usage *", "summary"],
        });
        sample.as_object().cloned().into_iter().collect()
    }

    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        validate_as(NAMES.key, entry, place, ctx)
    }

    fn secrets(&self, target: &Object) -> Secrets {
        let mut env: Vec<String> = Vec::new();
        for source in object_of(target, "env")
            .into_iter()
            .flatten()
            .filter_map(|(_, s)| s.as_str())
        {
            if !env.iter().any(|name| name == source) {
                env.push(source.to_owned());
            }
        }
        Secrets {
            env,
            ..Secrets::default()
        }
    }

    /// A working folder left by a killed run; start calls this only when no session is live.
    fn reap_stale<'a>(&'a self, _: &'a str, env: &'a Env) -> Boxed<'a, Vec<String>> {
        Box::pin(async move {
            if let Ok(state) = paths::state_dir(env) {
                let folder = js::path::join(&[&state, WORK_FOLDER]);
                // A link or a file in its place is removed itself, never what it leads to.
                if std::fs::symlink_metadata(&folder).is_ok_and(|found| found.is_dir()) {
                    std::fs::remove_dir_all(&folder).ok();
                } else {
                    std::fs::remove_file(&folder).ok();
                }
            }
            Vec::new()
        })
    }

    fn opening_message(&self, target: &Object, _: Option<&str>) -> String {
        let count = target.get("args").and_then(Value::as_array).map_or(0, Vec::len);
        format!(
            "{}, {count} fixed arguments, {}",
            shown(target, "program"),
            env_text(object_of(target, "env"))
        )
    }

    /// With ping, the program is found and the ping runs once; doctor (`checking`) leaves that run to its check.
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        let resolved = resolve_program(program_of(target), ctx.env);
        Box::pin(async move {
            let program = resolved.map_err(OpenFailed::from)?;
            let mut extras = Object::new();
            extras.insert("program".into(), program.clone().into());
            let opened = Opened {
                target: target.clone(),
                extras,
                ..Opened::default()
            };
            if target.contains_key("ping") && !ctx.checking {
                let ping = ping::Ping {
                    program: &program,
                    opened: &opened,
                    env: ctx.env,
                    secrets: ctx.secrets,
                    time_limit: ping::TIME_LIMIT,
                    stop: ctx.stop.clone(),
                };
                if let Some(line) = ping.run().await {
                    // A ping that a stop ended says nothing of the target.
                    let mut failed = OpenFailed::from(line);
                    failed.late = *ctx.stop.borrow();
                    return Err(failed);
                }
            }
            Ok(opened)
        })
    }

    /// The check of ksproxy doctor: the program is found as open finds it. Without ping nothing runs; with it the ping
    /// runs once.
    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        let resolved = resolve_program(program_of(&ctx.opened.target), ctx.env);
        Box::pin(async move {
            let (ok, detail) = match resolved {
                Ok(_) if !ctx.opened.target.contains_key("ping") => (true, "program found".to_owned()),
                Ok(program) => {
                    let ping = ping::Ping {
                        program: &program,
                        opened: ctx.opened,
                        env: ctx.env,
                        secrets: ctx.secrets,
                        time_limit: ping::doctor_limit(ctx.time_limit),
                        stop: ctx.stop,
                    };
                    match ping.run().await {
                        None => (true, "ping passed".to_owned()),
                        Some(line) => (false, line),
                    }
                }
                Err(error) => {
                    // Each run of control characters is one space.
                    let control = |c: char| matches!(c, '\0'..='\u{1f}' | '\u{7f}');
                    let mut text = String::new();
                    let mut in_run = false;
                    for c in error.chars() {
                        if !control(c) {
                            text.push(c);
                        } else if !in_run {
                            text.push(' ');
                        }
                        in_run = control(c);
                    }
                    (false, clip(&text, ping::MAX_LINE))
                }
            };
            Checkup {
                ok,
                detail,
                way_out: None,
            }
        })
    }

    /// The seconds between two pings of an opened target; without ping there is nothing to probe.
    fn probe_every(&self, opened: &Opened) -> ProbeEvery {
        let every = opened.target.get("pingEvery").and_then(Value::as_u64);
        every.map_or(ProbeEvery::Never, ProbeEvery::Seconds)
    }

    /// The owner's ping of the health check; None without one, so that the call service is asked.
    fn probe<'a>(&'a self, _: &'a Object, ctx: CheckCtx<'a>) -> Boxed<'a, Option<String>> {
        Box::pin(async move {
            if !ctx.opened.target.contains_key("ping") {
                return None;
            }
            let program = ctx.opened.extras.get("program").and_then(Value::as_str);
            let ping = ping::Ping {
                program: program.unwrap_or_default(),
                opened: ctx.opened,
                env: ctx.env,
                secrets: ctx.secrets,
                time_limit: ping::TIME_LIMIT,
                stop: ctx.stop,
            };
            let line = ping.run().await;
            Some(line.map_or_else(|| "up".to_owned(), |line| format!("{}{line}", ping::FAILED)))
        })
    }

    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        let target = &opened.target;
        let mut record = Object::new();
        record.insert("kind".into(), "command".into());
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
        if let Some(program) = opened.extras.get("program") {
            record.insert("program".into(), program.clone());
        }
        copy(&mut record, &["args", "env"]);
        let plain: Vec<&String> = object_of(target, "plainEnv")
            .into_iter()
            .flatten()
            .map(|(k, _)| k)
            .collect();
        if !plain.is_empty() {
            record.insert("plainEnv".into(), json!(plain));
        }
        record.insert("state".into(), "up".into());
        if ctx.reviewed {
            record.insert("review".into(), true.into());
        }
        record
    }

    /// The state of probe, or that of the call service for a target without ping.
    fn down_message(&self, _: &Object, state: &str, _: &Opened) -> String {
        let line = state.strip_prefix(ping::FAILED);
        line.unwrap_or("the call service is not answering").to_owned()
    }

    /// The UP line of a target with a ping; None leaves `back_message`.
    fn up_message(&self, opened: &Opened) -> Option<String> {
        let ping = opened.target.contains_key("ping");
        ping.then(|| "the ping passed".to_owned())
    }

    fn back_message(&self) -> &'static str {
        "the call service is back"
    }

    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        decide_command(target, input, env)
    }

    fn has_word_places(&self) -> bool {
        true
    }

    fn word_places(&self, input: &Value) -> Option<Places> {
        input.as_str().map(command_places)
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
        Box::pin(async move { run(target, decided.argv.as_deref().unwrap_or_default(), ctx).await })
    }

    /// The warnings of the block list, then those of allow.
    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> {
        let allow = Allow::Rules(rules_of(target, "allow"));
        let block = rules_of(target, "block");
        let (mut first, dead): (Vec<String>, Vec<String>) = block_warnings(&allow, &block)
            .into_iter()
            .partition(|w| w.starts_with("block["));
        first.extend(never_blocks(program_of(target), &rules_of(target, "allow"), &block));
        first.sort_by_key(|w| index_of(w));
        first.extend(allow_warnings(&allow));
        first.extend(dead);
        Some(first)
    }

    /// The forms of a secret that a program may print, where they differ from the value: without the spaces and line
    /// ends at its ends, written inside a JSON text, and the forms of `echo_forms`.
    fn hidden_forms(&self, target: &Object, secrets: &Env) -> Vec<String> {
        // In the order that the target names them, which is the order that Node holds them in.
        let names = self.secrets(target).env;
        let others = secrets.iter().filter(|(name, _)| !names.contains(name)).map(|(_, v)| v);
        let values: Vec<&str> = names
            .iter()
            .filter_map(|name| secrets.get(name))
            .chain(others)
            .map(String::as_str)
            .collect();
        let own: Vec<String> = values.iter().flat_map(|v| trimmed_forms(v)).collect();
        let mut all = values.clone();
        all.extend(own.iter().map(String::as_str));
        let json = shared::json_body_forms(&all);
        let mut forms = own;
        forms.extend(json);
        forms.extend(values.iter().flat_map(|v| shared::echo_forms(v)));
        forms
    }

    fn for_check(&self, target: &Object, ctx: &ForCheckCtx<'_>) -> Result<Object, String> {
        let program = resolve_program(program_of(target), ctx.env)?;
        let mut target = target.clone();
        target.insert("program".into(), program.into());
        Ok(target)
    }

    fn cut_hint(&self) -> Option<&'static str> {
        Some("a narrower command or option")
    }

    fn agent_section(&self, target: &Object) -> String {
        section(target, "Command target", TOOL.name)
    }

    fn own_kind(
        &self,
        name: &str,
        label: Option<&str>,
        description: Option<&str>,
        definition: &Object,
    ) -> Option<Arc<dyn Kind>> {
        Some(Arc::new(own::OwnKind::new(name, label, description, definition)))
    }
}

/// The section of `AGENT.md` of a target of the command kind, or of a kind of the owner.
fn section(target: &Object, title: &str, tool: &str) -> String {
    let name = shown(target, "name");
    let description = if target.get("description").is_some_and(js::is_truthy) {
        format!(" - {}", shown(target, "description"))
    } else {
        String::new()
    };
    let allow = Allow::read(target.get("allow").unwrap_or(&Value::Null)).unwrap_or(Allow::Rules(Vec::new()));
    let mut lines = vec![
        format!("### {title} `{name}`{description}"),
        String::new(),
        format!(
            "- Tool: `{tool}` with `target: \"{name}\"`. The user fixed the program and its first arguments; give only the words that follow them."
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
    lines.push(format!("- {PLAIN_WORDS}"));
    lines.push("- `*` in a rule matches exactly one word and `...` any number of words, never a word that starts with `-`: a flag is allowed only where the user wrote it into a rule, or when the target has a reviewer and it approves a call that no rule matches. A word that repeats one of the options the user fixed is refused, unless a rule writes it.".to_owned());
    lines.push("- The program runs in an empty folder of its own, removed afterwards, with a small environment. Its output stops at the output limit.".to_owned());
    lines.push("- ksproxy does not know what this program does: the rules only say which words may be passed. Do not look for words that make it read files or start other programs.".to_owned());
    if target.get("review") == Some(&Value::Bool(true)) {
        lines.push(shared::REVIEWED.to_owned());
    }
    lines.join("\n")
}
