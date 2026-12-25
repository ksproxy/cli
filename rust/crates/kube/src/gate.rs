//! The gate of a kubectl call (`argsRefusal` and `hardRefusalDetail` of src/kinds/kubernetes/cluster.js): what no
//! rule opens, and what only a rule that names the word opens.

use crate::READ_VERBS;
use crate::reading::{Item, Sep, alternative_items, split_top};
use ksp_base::allowlist::{self, Refusal, with_at};
use ksp_base::file_limits::{LimitsChecker, Reach};
use ksp_base::file_roots::file_roots_refusal;
use ksp_base::text::clip;
use ksp_base::{Env, js, paths};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;

/// Why the gate refuses.
pub struct Gate {
    pub refusal: Refusal,
    /// No rule can lift it.
    pub never: bool,
}

impl Gate {
    fn new(reason: impl Into<String>, short: impl Into<String>) -> Gate {
        Gate {
            refusal: Refusal::new(reason, short),
            never: false,
        }
    }

    fn never(mut self) -> Gate {
        self.never = true;
        self
    }

    fn needs(mut self, needs: &str) -> Gate {
        self.refusal = self.refusal.needs(needs);
        self
    }

    fn at(mut self, at: usize) -> Gate {
        self.refusal = with_at(self.refusal, vec![at], None);
        self
    }
}

/// The verbs whose words after "--" are a command for a container.
pub(crate) const CONTAINER_VERBS: [&str; 3] = ["exec", "run", "debug"];

/// The flags that take no value, so that the word after them is not their value.
pub(crate) const NO_VALUE_FLAGS: [&str; 38] = [
    "-A",
    "--all-namespaces",
    "--all",
    "-w",
    "--watch",
    "--watch-only",
    "--show-labels",
    "--show-kind",
    "--no-headers",
    "--ignore-not-found",
    "--show-managed-fields",
    "--output-watch-events",
    "--show-events",
    "-R",
    "--recursive",
    "--follow",
    "--timestamps",
    "--previous",
    "--all-containers",
    "--prefix",
    "--ignore-errors",
    "--all-pods",
    "--server-side",
    "--force-conflicts",
    "--overwrite",
    "--force",
    "--now",
    "--save-config",
    "--list",
    "--delete-emptydir-data",
    "--ignore-daemonsets",
    "--disable-eviction",
    "--namespaced",
    "--cached",
    "--client",
    "--quiet",
    "-q",
    "--sum",
];

pub(crate) fn takes_no_value(name: &str) -> bool {
    NO_VALUE_FLAGS.contains(&name)
}

const CLOSED_FLAGS: [&str; 7] = [
    "--kubeconfig",
    "--context",
    "--cluster",
    "--user",
    "--server",
    "-s",
    "--proxy-url",
];
const ADDRESS_FLAGS: [&str; 3] = ["--server", "-s", "--proxy-url"];
const VALUE_FIRST: [char; 3] = ['n', 'l', 'o'];
const EVERY_VERB_FLAGS: [&str; 2] = ["-n", "--namespace"];
const NOT_NAMED: &str = "no rule of this target names it";
const MANIFEST_FLAGS: [&str; 3] = ["-f", "--filename", "--patch-file"];
const FROM_FILE_KINDS: [&str; 2] = ["configmap", "cm"];

const VERBS: [&str; 29] = [
    "get",
    "describe",
    "logs",
    "top",
    "explain",
    "api-resources",
    "api-versions",
    "version",
    "events",
    "auth",
    "cluster-info",
    "apply",
    "create",
    "delete",
    "patch",
    "replace",
    "rollout",
    "scale",
    "autoscale",
    "label",
    "annotate",
    "set",
    "expose",
    "wait",
    "diff",
    "cordon",
    "uncordon",
    "drain",
    "taint",
];

fn is_verb(verb: &str) -> bool {
    VERBS.contains(&verb)
}

const FLAGS: &str = "-n --namespace -A --all-namespaces -l --selector --field-selector --all \
-o --output -w --watch --watch-only --show-labels --show-kind --no-headers \
--sort-by --ignore-not-found --chunk-size --show-managed-fields --output-watch-events \
-L --label-columns --subresource --show-events \
-f --filename -R --recursive --patch-file \
--follow --tail --since --since-time --timestamps --previous --all-containers \
-c --container --prefix --limit-bytes --max-log-requests --pod-running-timeout \
--ignore-errors --all-pods \
--dry-run --server-side --force-conflicts --field-manager --validate --overwrite \
--wait --timeout --grace-period --force --cascade --now --replicas \
--current-replicas --resource-version --type -p --patch --revision --to-revision \
--for --containers --request-timeout --save-config --from-literal \
--min --max --cpu-percent --port --target-port --name --protocol --labels \
--list -e --env --from --keys \
--from-file \
--delete-emptydir-data --ignore-daemonsets --disable-eviction --pod-selector \
--skip-wait-for-delete-timeout \
--api-version --namespaced --api-group --verbs --categories --cached --client \
--quiet -q --sum";

fn known_flag(name: &str) -> bool {
    FLAGS.split(' ').any(|flag| flag == name)
}

/// A part that is `secret` or `secrets`, alone or before "." or "/", in any letter case.
pub(crate) fn is_secret_word(part: &str) -> bool {
    let lower = part.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("secret") else {
        return false;
    };
    let rest = rest.strip_prefix('s').unwrap_or(rest);
    rest.is_empty() || rest.starts_with(['.', '/'])
}

/// Whether a word, or its part after the first "=", has a part (split on ",") that names a secret resource.
pub(crate) fn secret_word(arg: &str) -> bool {
    let after = arg.split_once('=').map(|(_, after)| after);
    std::iter::once(arg)
        .chain(after)
        .any(|candidate| candidate.split(',').any(|part| is_secret_word(js::trim(part))))
}

pub(crate) fn flag_name(arg: &str) -> String {
    let head = arg.split('=').next().unwrap_or_default();
    if head.starts_with("--") {
        head.replace('_', "-")
    } else {
        head.to_owned()
    }
}

fn takes_next(verb: &str, arg: &str) -> bool {
    if arg.contains('=') {
        return false;
    }
    let name = flag_name(arg);
    name == "-o"
        || name == "--output"
        || name == "--from-file"
        || (MANIFEST_FLAGS.contains(&name.as_str()) && !(name == "-f" && verb == "logs"))
}

/// The index of the first "--" that stands where a flag may stand.
fn terminator_at(args: &[String]) -> Option<usize> {
    let verb = args.first()?;
    let mut i = 1;
    while let Some(arg) = args.get(i) {
        if arg == "--" {
            return Some(i);
        }
        if arg.starts_with('-') && takes_next(verb, arg) {
            i += 1;
        }
        i += 1;
    }
    None
}

fn control(c: char) -> bool {
    c <= '\u{1f}' || ('\u{7f}'..='\u{9f}').contains(&c)
}

const SHAPE: (&str, &str) = (
    "arguments must be a non-empty list of non-empty single-line strings without control characters",
    "invalid arguments",
);

/// Why the arguments cannot be a kubectl command at all.
pub fn args_refusal(args: &[String]) -> Option<Refusal> {
    let bad = |a: &String| a.is_empty() || a.len() > 4096 || a.chars().any(control);
    (args.is_empty() || args.iter().any(bad)).then(|| Refusal::new(SHAPE.0, SHAPE.1))
}

/// The words of a call, when its input is a list of texts that can be a command.
pub(crate) fn words_of(input: &Value) -> Result<Vec<String>, Refusal> {
    let words = input.as_array().and_then(|list| {
        list.iter()
            .map(|word| word.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
    });
    match words {
        Some(words) => match args_refusal(&words) {
            Some(refusal) => Err(refusal),
            None => Ok(words),
        },
        None => Err(Refusal::new(SHAPE.0, SHAPE.1)),
    }
}

/// The checks of the verb and of the words that only mean something with it.
fn verb_refusal(args: &[String], is_named: &dyn Fn(usize) -> bool) -> Option<Gate> {
    let verb = args.first()?.as_str();
    if verb.starts_with('-') {
        return Some(
            Gate::new(
                "put the verb first (for example: get pods -n web); flags go after it",
                "verb must come first",
            )
            .never()
            .at(0),
        );
    }
    if verb == "config" {
        return Some(
            Gate::new(
                "the \"config\" command is not available through this proxy: it works on the session file of ksproxy, not on the cluster",
                "verb \"config\" unavailable",
            )
            .never()
            .at(0),
        );
    }
    if !is_verb(verb) && !is_named(0) {
        return Some(
            Gate::new(
                format!("the \"{verb}\" command is not allowed here: {NOT_NAMED}"),
                format!("verb \"{}\" unavailable", clip(verb, 20)),
            )
            .at(0),
        );
    }
    let unnamed = |word: &str| {
        args.iter()
            .enumerate()
            .position(|(i, a)| i > 0 && a == word && !(is_named(0) && is_named(i)))
    };
    if verb == "create"
        && let Some(at) = unnamed("token")
    {
        return Some(
            Gate::new(
                format!("\"create token\" is not allowed here: it would hand out a credential, and {NOT_NAMED}"),
                "create token",
            )
            .at(at),
        );
    }
    if verb == "cluster-info"
        && let Some(at) = unnamed("dump")
    {
        return Some(
            Gate::new(
                format!("\"cluster-info dump\" is not allowed here: it writes files and dumps cluster state, and {NOT_NAMED}"),
                "cluster-info dump",
            )
            .at(at),
        );
    }
    let second = args.get(1).map(String::as_str);
    if verb == "auth" && second != Some("can-i") && second != Some("whoami") && !(is_named(0) && is_named(1)) {
        return Some(
            Gate::new(
                format!("only \"auth can-i\" and \"auth whoami\" are allowed here, or a word after \"auth\" that a rule writes: {NOT_NAMED}"),
                "auth: only can-i, whoami",
            )
            .at(1.min(args.len() - 1)),
        );
    }
    if verb == "apply"
        && let Some(at) = unnamed("edit-last-applied")
    {
        return Some(
            Gate::new(
                format!("\"apply edit-last-applied\" is not allowed here: it opens an editor, and {NOT_NAMED}"),
                "opens an editor",
            )
            .at(at),
        );
    }
    None
}

/// A word of this machine that must be named, for a verb outside the list.
fn local_path_refusal(args: &[String], is_named: &dyn Fn(usize) -> bool, dash: Option<usize>) -> Option<Gate> {
    let verb = args.first()?.as_str();
    if is_verb(verb) {
        return None;
    }
    let word = |arg: &str, i: usize| {
        i > 0 && Some(i) != dash && (dash.is_some_and(|dash| i > dash) || !arg.starts_with('-')) && !is_named(i)
    };
    if verb == "cp" {
        let local = args
            .iter()
            .enumerate()
            .position(|(i, arg)| word(arg, i) && !arg.contains(':'));
        return local.map(|at| {
            Gate::new(
                "a path on this machine must be written in the rule for \"cp\"",
                "cp: local path not named",
            )
            .at(at)
        });
    }
    let end = dash.filter(|_| CONTAINER_VERBS.contains(&verb)).unwrap_or(args.len());
    let path_like = |arg: &str| arg.starts_with(['/', '.', '~']) || arg.contains("://");
    let local = args
        .iter()
        .take(end)
        .enumerate()
        .position(|(i, arg)| word(arg, i) && (verb == "kustomize" || path_like(arg)));
    local.map(|at| {
        Gate::new(
            format!("a path on this machine or an address must be written in the rule for \"{verb}\""),
            "path not named",
        )
        .at(at)
    })
}

/// Whether a rule writes the command whole, with no open part.
fn closed_rule(rule: Option<&str>, args: &[String]) -> bool {
    let Some(rule) = rule else { return false };
    if !allowlist::is_regex_rule(rule) {
        return !js::split_space(js::trim(rule))
            .iter()
            .any(|token| *token == "*" || *token == "...");
    }
    split_top(allowlist::regex_source(rule), '|').iter().any(|alternative| {
        let mut pieces = Vec::new();
        for item in alternative_items(alternative) {
            match item {
                Item::Sep(Sep::Space) => {}
                Item::Text { words: Some(words), .. } => pieces.push(words),
                _ => return false,
            }
        }
        pieces.len() == args.len() && pieces.iter().zip(args).all(|(words, arg)| words.contains(arg))
    })
}

/// The refusal of a kustomize command that `local_path_refusal` let pass.
fn kustomize_refusal(
    args: &[String],
    is_named: &dyn Fn(usize) -> bool,
    dash: Option<usize>,
    rule: Option<&str>,
) -> Option<Gate> {
    let glued = args
        .iter()
        .enumerate()
        .position(|(i, arg)| i > 0 && arg.starts_with('-') && arg.contains('=') && !is_named(i));
    if let Some(at) = glued {
        let name = flag_name(args.get(at).map_or("", String::as_str));
        return Some(
            Gate::new(
                format!("the value of {name} must be written in the rule for \"kustomize\", as the whole word"),
                "flag value not named",
            )
            .at(at),
        );
    }
    let end = dash.unwrap_or(args.len());
    let mut folder = end + 1 < args.len();
    let mut i = 1;
    while i < end && !folder {
        let arg = args.get(i).map_or("", String::as_str);
        if !arg.starts_with('-') {
            folder = true;
        } else if !arg.contains('=') && !takes_no_value(arg) {
            i += 1;
        }
        i += 1;
    }
    if folder || closed_rule(rule, args) {
        return None;
    }
    Some(Gate::new(
        "give kustomize a folder, written in the rule (\".\" may be written); without one it builds the working folder of ksproxy",
        "kustomize: no folder",
    ))
}

/// The letter of a combined short word that pflag may read as -s or as -f.
fn bundle_flag(arg: &str, verb: &str) -> Option<char> {
    for letter in arg.chars().skip(1) {
        if letter == 's' || (letter == 'f' && verb != "logs") {
            return Some(letter);
        }
        if VALUE_FIRST.contains(&letter) {
            return None;
        }
    }
    None
}

/// What the gate reads of a target and of the machine.
pub struct Options<'a> {
    /// `manifestRoots` and `fileRoots` of the target, or an empty list.
    pub manifest_roots: &'a Value,
    pub file_roots: &'a Value,
    /// The files that ksproxy protects; None when they are no list.
    pub protected: Option<&'a [String]>,
    pub protected_problem: bool,
    pub env: &'a Env,
}

/// The entries of a list of paths; one that is no text resolves to nothing.
fn path_list(value: &Value) -> Vec<String> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .map(|entry| entry.as_str().map_or_else(|| "\0".to_owned(), str::to_owned))
        .collect()
}

/// The real path as the system names it: on macOS in the letters of the disk. A path with a start of `MAC_STARTS` has
/// none there.
fn named(real: &str, platform: &str) -> Option<String> {
    let real = paths::drop_data_volume(real, platform);
    let under = |start: &&str| real.strip_prefix(*start).is_some_and(|rest| rest.starts_with('/'));
    (platform != "darwin" || !paths::MAC_STARTS.iter().any(under)).then_some(real)
}

/// The path is taken as it is written: ".." after a link goes where the link leads, and an empty text is no path.
fn real_path(path: &str) -> Option<String> {
    let real = fs::canonicalize(path).ok()?;
    named(&real.to_string_lossy(), paths::PLATFORM)
}

fn manifest_refusal(flag: &str, value: Option<&str>, options: &Options<'_>) -> Option<Gate> {
    let Some(value) = value else {
        return Some(Gate::new(
            format!("the flag {flag} needs a path"),
            format!("{flag} needs a path"),
        ));
    };
    let lower = value.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || value == "-" {
        return Some(Gate::new(
            format!("{flag} only accepts a local path inside the configured manifestRoots"),
            format!("{flag}: not a local file"),
        ));
    }
    let roots = path_list(options.manifest_roots);
    if roots.is_empty() {
        return Some(
            Gate::new(
                format!("{flag} is refused because this target has no manifestRoots configured"),
                "no manifestRoots",
            )
            .needs("set \"manifestRoots\" on the target"),
        );
    }
    let Some(real) = js::path::resolve(&[value])
        .ok()
        .and_then(|resolved| real_path(&resolved))
    else {
        return Some(Gate::new(
            format!("{flag} path does not exist: {value}"),
            format!("{flag}: file not found"),
        ));
    };
    let inside = roots
        .iter()
        .filter_map(|root| real_path(root))
        .any(|root| root == "/" || real == root || real.starts_with(&format!("{root}/")));
    if !inside {
        return Some(Gate::new(
            format!("{flag} path is outside the configured manifestRoots"),
            format!("{flag}: outside manifestRoots"),
        ));
    }
    // Whatever the roots, never ksproxy's own state folder, which holds the private files of keys and kubeconfigs.
    let state = match paths::root_state_dir(options.env) {
        Ok(folder) => real_path(&folder),
        Err(problem) => return Some(Gate::new(problem, "invalid arguments").never()),
    };
    if state.is_some_and(|state| real == state || real.starts_with(&format!("{state}/"))) {
        return Some(
            Gate::new(
                format!("{flag}: ksproxy's own files are off limits"),
                format!("{flag}: ksproxy files"),
            )
            .never(),
        );
    }
    let regular = fs::metadata(&real).is_ok_and(|meta| meta.is_file());
    (!regular).then(|| {
        Gate::new(
            format!("{flag} must name a single file inside the configured manifestRoots, not a directory"),
            format!("{flag}: not a single file"),
        )
    })
}

/// The path of a `--from-file` value, as kubectl reads it.
fn from_file_path(value: &str) -> Option<&str> {
    let parts: Vec<&str> = value.split('=').collect();
    match parts.as_slice() {
        [path] => Some(path),
        [key, path] if !key.is_empty() && !path.is_empty() => Some(path),
        _ => None,
    }
}

fn from_file_refusal(args: &[String], value: Option<&str>, options: &Options<'_>, named: bool) -> Option<Gate> {
    let Some(value) = value.filter(|value| !value.is_empty()) else {
        return Some(Gate::new(
            "the flag --from-file needs a path",
            "--from-file needs a path",
        ));
    };
    let create = args.first().is_some_and(|a| a == "create")
        && args.get(1).is_some_and(|a| FROM_FILE_KINDS.contains(&a.as_str()));
    if !named && !create {
        return Some(Gate::new(
            format!(
                "--from-file is only allowed here as: create configmap NAME --from-file=PATH, or where a rule writes --from-file: {NOT_NAMED}"
            ),
            "--from-file: only create configmap",
        ));
    }
    if value.contains([',', '"']) {
        return Some(Gate::new(
            "--from-file takes one path: a comma or a double quote is not allowed in it",
            "--from-file: comma or quote",
        ));
    }
    let Some(given) = from_file_path(value) else {
        return Some(Gate::new(
            "--from-file takes PATH or KEY=PATH",
            "--from-file: PATH or KEY=PATH",
        ));
    };
    let roots = path_list(options.file_roots);
    let protected = options.protected.filter(|_| !options.protected_problem);
    let problem = file_roots_refusal("--from-file", given, &roots, protected, options.env, paths::PLATFORM)?;
    let gate = Gate::new(problem.reason, problem.short);
    Some(if roots.is_empty() {
        gate.needs("set \"fileRoots\" on the target")
    } else {
        gate
    })
}

/// The check of one flag word at index `i`, and how many words after it it takes.
fn flag_check(
    args: &[String],
    i: usize,
    is_named: &dyn Fn(usize) -> bool,
    options: &Options<'_>,
) -> Result<usize, Gate> {
    let verb = args.first().map_or("", String::as_str);
    let arg = args.get(i).map_or("", String::as_str);
    let combined = !arg.starts_with("--") && js::len(arg) > 2 && arg.encode_utf16().nth(2) != Some(u16::from(b'='));
    let letter = combined.then(|| bundle_flag(arg, verb)).flatten();
    let name = if letter == Some('s') {
        "-s".to_owned()
    } else {
        flag_name(arg)
    };
    if CLOSED_FLAGS.contains(&name.as_str()) {
        let reason = if ADDRESS_FLAGS.contains(&name.as_str()) {
            format!(
                "the flag {name} chooses where the call goes, which ksproxy decides for this target, and cannot be given"
            )
        } else {
            format!("the flag {name} is set by ksproxy for this target and cannot be given")
        };
        return Err(Gate::new(reason, format!("flag {} unavailable", clip(&name, 30))).never());
    }
    if combined {
        if !is_named(i) {
            return Err(Gate::new(
                "write short flags separately (for example \"-o json\", not \"-ojson\")",
                "combined short flags",
            ));
        }
        if letter == Some('f') {
            return Err(Gate::new(
                "write -f apart from its path (for example \"-f FILE\"), so that the path is checked against manifestRoots",
                "combined short flags",
            )
            .never());
        }
        return Ok(0);
    }
    let known = if is_verb(verb) {
        known_flag(&name)
    } else {
        EVERY_VERB_FLAGS.contains(&name.as_str())
    };
    if !known && !is_named(i) {
        return Err(Gate::new(
            format!("the flag {name} is not allowed here: {NOT_NAMED}"),
            format!("flag {} unavailable", clip(&name, 30)),
        ));
    }
    let (value, consumed) = match arg.split_once('=') {
        Some((_, value)) => (Some(value), 0),
        None => match args.get(i + 1) {
            Some(next) => (Some(next.as_str()), 1),
            None => (None, 0),
        },
    };
    if name == "-o" || name == "--output" {
        let named = value.is_some() && is_named(i + consumed);
        return match value {
            Some(value) if output_ok(value) || named => Ok(consumed),
            _ => Err(Gate::new(
                "output format must be one of: json, yaml, wide, name, jsonpath=..., jsonpath-as-json=..., custom-columns=...",
                "output format",
            )),
        };
    }
    if MANIFEST_FLAGS.contains(&name.as_str()) && !(name == "-f" && verb == "logs") {
        return manifest_refusal(&name, value, options).map_or(Ok(consumed), Err);
    }
    if name == "--from-file" {
        return from_file_refusal(args, value, options, is_named(i)).map_or(Ok(consumed), Err);
    }
    Ok(0)
}

fn output_ok(value: &str) -> bool {
    if ["json", "yaml", "wide", "name"].contains(&value) {
        return true;
    }
    ["jsonpath=", "jsonpath-as-json=", "custom-columns="]
        .iter()
        .filter_map(|prefix| value.strip_prefix(prefix))
        .any(|rest| !rest.is_empty() && !rest.contains(['\n', '\r', '\u{2028}', '\u{2029}']))
}

/// What a word reaches, asked once for each word (`kubeReach`): relative words are read from the folder kubectl runs
/// in.
pub struct KubeReach(RefCell<(LimitsChecker, HashMap<String, Option<Reach>>)>);

impl KubeReach {
    pub fn new(env: &Env) -> Result<KubeReach, String> {
        let from = js::path::cwd().map_err(|error| js::system_error(&error, "uv_cwd", &[]))?;
        let checker = LimitsChecker::new(&from, env, true, false)?;
        Ok(KubeReach(RefCell::new((checker, HashMap::new()))))
    }

    fn reach(&self, word: &str) -> Option<Reach> {
        let mut kept = self.0.borrow_mut();
        let (checker, seen) = &mut *kept;
        if let Some(found) = seen.get(word) {
            return *found;
        }
        let found = checker.check(word);
        seen.insert(word.to_owned(), found);
        found
    }
}

/// The gate. `named[i]` is true when the rule that is tried names `args[i]`. A named word passes the built-in lists;
/// the shape of the arguments, the verb first, config, the closed flags and the path checks hold for every word.
pub fn hard_refusal(
    args: &[String],
    named: &[bool],
    rule: Option<&str>,
    options: &Options<'_>,
    reach: &KubeReach,
) -> Option<Gate> {
    if let Some(refusal) = args_refusal(args) {
        return Some(Gate { refusal, never: false });
    }
    let is_named = |i: usize| named.get(i) == Some(&true);
    if let Some(problem) = verb_refusal(args, &is_named) {
        return Some(problem);
    }
    let verb = args.first()?.as_str();
    let dash = terminator_at(args);
    // After "--" the words of exec, run and debug are a command for a container, and are not tested.
    let tested = dash.filter(|_| CONTAINER_VERBS.contains(&verb)).unwrap_or(args.len());
    let secret = args
        .iter()
        .take(tested)
        .enumerate()
        .position(|(i, arg)| !is_named(i) && secret_word(arg));
    if let Some(at) = secret {
        return Some(
            Gate::new(
                format!("a secret resource is not allowed here: {NOT_NAMED}"),
                "secret resource",
            )
            .at(at),
        );
    }
    let mut i = 1;
    while let Some(arg) = args.get(i) {
        if !arg.starts_with('-') {
            i += 1;
            continue;
        }
        if arg == "--" {
            // pflag takes "--" as the value of a flag that waits for one, so the word before it may not be a flag.
            let dash_named = is_named(i) || (is_named(0) && !is_verb(verb));
            let after_flag = args.get(i - 1).is_some_and(|a| a.starts_with('-'));
            if dash_named && !after_flag {
                break;
            }
            let mut gate = Gate::new(
                "\"--\" must be written in a rule, after a word that is not a flag",
                "bare \"--\"",
            )
            .at(i);
            gate.never = after_flag;
            return Some(gate);
        }
        match flag_check(args, i, &is_named, options) {
            Ok(consumed) => i += consumed + 1,
            Err(gate) => return Some(gate.at(i)),
        }
    }
    // A word that no rule names is never a path into ksproxy's own state folder or into /proc, /dev/fd or /sys.
    for (i, arg) in args.iter().take(tested).enumerate() {
        let reached = if is_named(i) { None } else { reach.reach(arg) };
        let gate = match reached {
            Some(Reach::System) => Gate::new(
                format!(
                    "\"{arg}\" has a part in /proc, /dev/fd or /sys, which is refused: no rule of this cluster writes it"
                ),
                "system path",
            ),
            Some(Reach::State) => Gate::new(
                format!(
                    "\"{arg}\" is a path into ksproxy's own files, which are off limits: no rule of this cluster writes it"
                ),
                "ksproxy files",
            ),
            Some(Reach::Many) => Gate::new("too many paths in one word to check", "too many paths"),
            None => continue,
        };
        return Some(gate.at(i));
    }
    local_path_refusal(args, &is_named, dash).or_else(|| {
        (verb == "kustomize")
            .then(|| kustomize_refusal(args, &is_named, dash, rule))
            .flatten()
    })
}

/// Whether the verb only reads.
pub(crate) fn reads(verb: &str) -> bool {
    READ_VERBS.contains(&verb)
}

#[cfg(test)]
mod tests {
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

    use super::{named, real_path};

    // src/kinds/kubernetes/cluster.js, realpathOrNull
    #[test]
    fn a_real_path_is_named_as_the_system_names_it() {
        let kept = |real: &str, platform| named(real, platform);
        assert_eq!(kept("/System/Volumes/Data/w/a", "darwin").as_deref(), Some("/w/a"));
        assert_eq!(
            kept("/System/Volumes/Data/w/a", "linux").as_deref(),
            Some("/System/Volumes/Data/w/a")
        );
        for start in ["/.nofollow", "/.resolve", "/.vol"] {
            assert_eq!(kept(&format!("{start}/w/a"), "darwin"), None, "{start}");
            assert_eq!(kept(start, "darwin").as_deref(), Some(start));
            assert!(kept(&format!("{start}/w/a"), "linux").is_some());
        }
        assert_eq!(kept("/.volume/a", "darwin").as_deref(), Some("/.volume/a"));
    }

    // realpathOrNull takes a path as it is written, as `fs.realpathSync.native` does: nothing tidies it first
    #[test]
    fn a_path_is_taken_as_it_is_written() {
        let dir = std::env::temp_dir().join(format!("ksp-kube-real-{}", tmp_names::tag()));
        std::fs::create_dir_all(dir.join("far/inner")).expect("folders");
        std::os::unix::fs::symlink(dir.join("far/inner"), dir.join("link")).expect("a link");
        std::fs::write(dir.join("far/file"), "x").expect("a file");
        let dir = std::fs::canonicalize(&dir).expect("its real path");
        let at = |rest: &str| format!("{}/{rest}", dir.display());
        // ".." after a link is the folder above where the link leads.
        assert_eq!(real_path(&at("link/..")), Some(at("far")));
        assert_eq!(real_path(""), None);
        // As realpath(3) of Linux says of a file with a slash behind it.
        if cfg!(target_os = "linux") {
            assert_eq!(real_path(&at("far/file/")), None);
        }
        std::fs::remove_dir_all(&dir).expect("removed");
    }
}
