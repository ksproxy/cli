//! src/kinds/local/folder.js: which paths a command of a local target may name, and which folders may be one.

use crate::js::{self, path};
use crate::{Env, Object, paths};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;

const MAX_FOLDER_BYTES: usize = 400;
const MAX_VALUE_BYTES: usize = 512;
const MAX_JOINED_BYTES: usize = 1000;
const PSEUDO_ROOTS: [&str; 3] = ["/proc", "/dev", "/sys"];
const SECRET_NAMES: &[&str] = &[
    ".env",
    ".envrc",
    ".npmrc",
    ".pypirc",
    ".netrc",
    ".pgpass",
    ".my.cnf",
    ".git-credentials",
    ".htpasswd",
    ".dev.vars",
    ".vault-token",
    ".s3cfg",
    ".terraformrc",
    "credentials",
    "credentials.json",
    "kubeconfig",
    "secrets.toml",
    "id_rsa",
    "id_dsa",
    "id_ecdsa",
    "id_ed25519",
    "id_ecdsa_sk",
    "id_ed25519_sk",
    ".ssh",
    ".aws",
    ".gnupg",
    ".kube",
    ".azure",
];
const SECRET_ENDINGS: &[&str] = &[
    ".env",
    ".pem",
    ".key",
    ".p12",
    ".pfx",
    ".jks",
    ".keystore",
    ".ppk",
    ".kdbx",
    ".kubeconfig",
    ".tfstate",
    ".tfstate.backup",
    ".tfvars",
    ".tfvars.json",
];
const ENV_PREFIX: &str = ".env.";
const ENV_SHARED: &[&str] = &[".example", ".sample", ".template", ".dist"];

/// True when one part of a path is a name that usually holds secrets.
pub fn looks_secret(name: &str) -> bool {
    let lower = js::lower(name);
    if SECRET_NAMES.contains(&lower.as_str()) {
        return true;
    }
    if lower.starts_with(ENV_PREFIX) {
        return !ENV_SHARED.iter().any(|ending| lower.ends_with(ending));
    }
    SECRET_ENDINGS.iter().any(|ending| lower.ends_with(ending))
}

pub fn is_inside(child: &str, parent: &str, insensitive: bool) -> bool {
    let fold = |p: &str| if insensitive { js::lower(p) } else { p.to_owned() };
    let (child, parent) = (fold(child), fold(parent));
    child == parent
        || child
            .strip_prefix(&parent)
            .is_some_and(|rest| parent.ends_with('/') || rest.starts_with('/'))
}

/// The real path of the deepest part of a path that exists plus the rest appended, or the error number when it cannot
/// be examined.
struct Examined {
    real: Option<String>,
    code: Option<i32>,
}

fn lstat(p: &str) -> io::Result<()> {
    fs::symlink_metadata(p).map(|_| ())
}

fn examine(p: &str, lstat: &dyn Fn(&str) -> io::Result<()>, platform: &str) -> Examined {
    let failed = |e: &io::Error| Examined {
        real: None,
        code: e.raw_os_error(),
    };
    let found = |real: &str| Examined {
        real: Some(paths::drop_data_volume(real, platform)),
        code: None,
    };
    let mut current = p.to_owned();
    let mut rest: Vec<String> = Vec::new();
    loop {
        let exists = match lstat(&current) {
            Ok(()) => true,
            Err(e) if matches!(e.raw_os_error(), Some(libc::ENOENT | libc::ENOTDIR)) => false,
            Err(e) => return failed(&e),
        };
        let with_rest = |start: &str| {
            let mut parts = vec![start];
            parts.extend(rest.iter().rev().map(String::as_str));
            path::join(&parts)
        };
        if exists {
            return match fs::canonicalize(&current) {
                Ok(real) => found(&with_rest(&real.to_string_lossy())),
                Err(e) => failed(&e),
            };
        }
        let parent = path::dirname(&current);
        if parent == current {
            return found(&with_rest(&current));
        }
        rest.push(path::basename(&current, None));
        current = parent;
    }
}

/// The real path of the deepest part of `p` that exists, plus the rest appended. A path that cannot be examined
/// (dangling or looping link, permission, name too long) yields `None`.
pub fn realish(p: &str, platform: &str) -> Option<String> {
    examine(p, &lstat, platform).real
}

/// ksproxy's own folders, as written and resolved: the root state folder, every project included, and the config
/// folder.
pub(crate) fn own_dirs(env: &Env, platform: &str) -> Result<Vec<String>, String> {
    let mut dirs = Vec::new();
    for dir in [paths::root_state_dir(env)?, paths::config_dir(env)?] {
        let real = realish(&dir, platform);
        dirs.push(dir);
        dirs.extend(real);
    }
    Ok(dirs)
}

/// What `start` records as protected: the files kept from local targets and its own folders, as it sees them.
pub fn session_protected(files: &[String], env: &Env) -> Result<Vec<String>, String> {
    let mut seen = HashSet::new();
    Ok(files
        .iter()
        .cloned()
        .chain(own_dirs(env, paths::PLATFORM)?)
        .filter(|dir| seen.insert(dir.clone()))
        .collect())
}

const DEFAULT_PATH: &str = "/usr/bin:/bin";

/// PATH for a local command: absolute entries only, none inside any local target folder.
pub fn clean_path(value: &str, folders: &[String], platform: &str) -> String {
    let reals: Option<Vec<String>> = folders.iter().map(|folder| realish(folder, platform)).collect();
    let Some(reals) = reals else {
        return DEFAULT_PATH.into();
    };
    let kept: Vec<&str> = value
        .split(':')
        .filter(|entry| path::is_absolute(entry))
        .filter(|entry| {
            realish(entry, platform).is_some_and(|real| !reals.iter().any(|f| is_inside(&real, f, insensitive_here())))
        })
        .collect();
    if kept.is_empty() {
        DEFAULT_PATH.into()
    } else {
        kept.join(":")
    }
}

fn insensitive_here() -> bool {
    paths::is_case_insensitive(paths::PLATFORM)
}

fn inside(child: &str, parent: &str) -> bool {
    is_inside(child, parent, insensitive_here())
}

/// True when resolving `p` follows a symbolic link whose target lies in a per-process or device file system. Such a
/// link can resolve differently in this process and in the command that is started.
pub fn crosses_pseudo_fs(p: &str) -> bool {
    let split = |p: &str| -> Vec<String> { p.split('/').filter(|s| !s.is_empty()).map(str::to_owned).collect() };
    // The next part is the last of the list.
    // Without a working folder a relative path cannot be followed, which counts as crossing.
    let Ok(start) = path::resolve(&[p]) else {
        return true;
    };
    let mut pending = split(&start);
    pending.reverse();
    let mut current = "/".to_owned();
    let mut hops = 0;
    while let Some(part) = pending.pop() {
        let next = path::join(&[&current, &part]);
        let Ok(stat) = fs::symlink_metadata(&next) else {
            return false;
        };
        if !stat.file_type().is_symlink() {
            current = next;
            continue;
        }
        hops += 1;
        if hops > 40 {
            return true;
        }
        let Ok(link) = fs::read_link(&next) else {
            return true;
        };
        let target = path::resolve_in("/", &[&current, &link.to_string_lossy()]);
        if PSEUDO_ROOTS
            .iter()
            .any(|root| target == *root || target.starts_with(&format!("{root}/")))
        {
            return true;
        }
        let mut followed = split(&target);
        followed.reverse();
        pending.extend(followed);
        current = "/".to_owned();
    }
    false
}

pub const FOLDER_HOLDS_PROTECTED: &str = "folder contains a file that ksproxy keeps from local targets (a kubeconfig, key, CA or client file named in an inventory, or the --tls-key file of ksproxy expose)";

/// Why `cwd` may not be the folder of a local target, or `None`.
pub fn local_folder_problem(cwd: &str, env: &Env, protected: &[String], platform: &str) -> Option<String> {
    match paths::home_dir() {
        Ok(home) => local_folder_problem_at(cwd, env, protected, platform, &home),
        // Without a home folder nothing can be judged, so the folder is refused with that error.
        Err(error) => Some(error),
    }
}

fn local_folder_problem_at(cwd: &str, env: &Env, protected: &[String], platform: &str, home: &str) -> Option<String> {
    // "" is what a target without a folder gives, and would stand for the folder that ksproxy runs in.
    let real = match realish(cwd, platform) {
        Some(real) if !cwd.is_empty() && !crosses_pseudo_fs(cwd) => real,
        _ => return Some("folder cannot be resolved".into()),
    };
    if real.len() > MAX_FOLDER_BYTES {
        return Some("folder path is too long".into());
    }
    let home = realish(home, platform).unwrap_or_else(|| home.to_owned());
    if real == "/" || inside(&home, &real) {
        return Some(format!("folder is too broad: pick a project folder, not {cwd}"));
    }
    let own = match own_dirs(env, platform) {
        Ok(own) => own,
        Err(error) => return Some(error),
    };
    for dir in own {
        if inside(&dir, &real) || inside(&real, &dir) {
            return Some("folder overlaps ksproxy's own files".into());
        }
    }
    for file in protected.iter().filter(|file| !file.is_empty()) {
        let resolved = realish(file, platform);
        if inside(file, &real) || resolved.is_some_and(|r| inside(&r, &real)) {
            return Some(FOLDER_HOLDS_PROTECTED.into());
        }
    }
    None
}

/// `[A-Za-z0-9_.][A-Za-z0-9_./-]*`: what a wildcard may match. Flags are never plain.
fn is_plain(arg: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.');
    arg.bytes().next().is_some_and(plain) && arg.bytes().all(|b| plain(b) || matches!(b, b'/' | b'-'))
}

/// The argument as a one-element list when a wildcard may match it, else `None`.
pub fn plain_values(arg: &str) -> Option<Vec<String>> {
    is_plain(arg).then(|| vec![arg.to_owned()])
}

/// The texts of a list field, without what is no text or empty.
fn entries<'a>(target: &'a Object, field: &str) -> impl Iterator<Item = &'a str> {
    target
        .get(field)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|entry| !entry.is_empty())
}

pub fn protected_paths(target: &Object, env: &Env, platform: &str) -> Result<Vec<String>, String> {
    let own = [paths::root_state_dir(env)?, paths::config_dir(env)?];
    let listed = own
        .iter()
        .map(String::as_str)
        .chain(entries(target, "protected"))
        .filter(|p| !p.is_empty());
    let mut out = Vec::new();
    for p in listed {
        out.push(p.to_owned());
        out.extend(realish(p, platform));
    }
    Ok(out)
}

/// The target's own protect entries inside `folder`, as written and by real path.
pub fn guarded_paths(target: &Object, folder: &str, platform: &str) -> Vec<String> {
    let mut out = Vec::new();
    for entry in entries(target, "protect") {
        let joined = path::join(&[folder, entry]);
        let real = realish(&joined, platform);
        out.push(joined);
        out.extend(real);
    }
    out
}

/// The folder of the target. None, and so nothing is inside it, when it names none: "" would stand for the folder that
/// ksproxy runs in.
fn cwd_of(target: &Object) -> Option<&str> {
    target.get("cwd").and_then(Value::as_str).filter(|cwd| !cwd.is_empty())
}

/// Why something is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub reason: String,
    pub short: String,
}

fn problem(reason: impl Into<String>, short: &str) -> Option<Problem> {
    Some(Problem {
        reason: reason.into(),
        short: short.into(),
    })
}

/// What one decision needs about the target, worked out once: its real folder, its protected locations and its protect
/// entries.
pub struct LocalScope {
    pub platform: String,
    pub cwd_real: Option<String>,
    pub protected_list: Vec<String>,
    pub guarded: Vec<String>,
    checked: HashMap<String, Option<Problem>>,
}

/// An error when ksproxy's own folders cannot be worked out: then nothing may be decided.
pub fn local_scope(target: &Object, env: &Env, platform: &str) -> Result<LocalScope, String> {
    let cwd = cwd_of(target);
    let cwd_real = cwd.and_then(|cwd| realish(cwd, platform));
    Ok(LocalScope {
        platform: platform.to_owned(),
        protected_list: protected_paths(target, env, platform)?,
        guarded: cwd_real
            .as_deref()
            .or(cwd)
            .map_or_else(Vec::new, |folder| guarded_paths(target, folder, platform)),
        cwd_real,
        checked: HashMap::new(),
    })
}

/// Drops empty and "." segments: a/./b and a//b mean a/b. ".." is never simplified.
fn simplify(value: &str) -> String {
    let parts: Vec<&str> = value.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    let root = if value.starts_with('/') { "/" } else { "" };
    format!("{root}{}", parts.join("/"))
}

fn too_long() -> Option<Problem> {
    problem("the argument is too long to check", "argument too long")
}

/// `None` when the value is acceptable. With `secret_names` false the last check, of the names that usually hold
/// secrets, is left out: a word that a regex rule writes out is checked so.
pub fn value_problem(value: &str, target: &Object, scope: &LocalScope, secret_names: bool) -> Option<Problem> {
    if value.len() > MAX_VALUE_BYTES {
        return too_long();
    }
    if value.split('/').any(|part| part == "..") {
        return problem(format!("the argument {value} contains \"..\""), "contains \"..\"");
    }
    let outside = || {
        problem(
            format!("the argument {value} points outside this target's folder"),
            "outside the folder",
        )
    };
    let Some(folder) = scope.cwd_real.as_deref().or(cwd_of(target)) else {
        return outside();
    };
    let simple = simplify(value);
    let joined = match simple.as_str() {
        s if path::is_absolute(s) => s.to_owned(),
        "" => folder.to_owned(),
        s => format!("{folder}/{s}"),
    };
    if joined.len() > MAX_JOINED_BYTES {
        return too_long();
    }
    let found = examine(&joined, &lstat, &scope.platform);
    let unresolvable = || {
        problem(
            format!("the argument {value} is a link that cannot be resolved"),
            "unresolvable link",
        )
    };
    if found.code == Some(libc::ELOOP) {
        return unresolvable();
    }
    if crosses_pseudo_fs(&joined) {
        return problem(
            format!("the argument {value} goes through a link into /proc, /dev or /sys"),
            "system link",
        );
    }
    let Some(real) = found.real else {
        if found.code == Some(libc::ENOENT) {
            return unresolvable();
        }
        return problem(format!("the argument {value} cannot be examined"), "cannot be examined");
    };
    let Ok(resolved) = path::resolve(&[&joined]) else {
        return problem(format!("the argument {value} cannot be examined"), "cannot be examined");
    };
    for dir in &scope.protected_list {
        if inside(&resolved, dir) || inside(&real, dir) || inside(dir, &real) {
            return problem("ksproxy's own files are off limits", "ksproxy files");
        }
    }
    let Some(cwd_real) = &scope.cwd_real else {
        return outside();
    };
    if !inside(&real, cwd_real) {
        return outside();
    }
    for guarded in &scope.guarded {
        if is_inside(&resolved, guarded, true) || is_inside(&real, guarded, true) || is_inside(guarded, &real, true) {
            return problem(
                format!("the argument {value} is, lies inside or contains a path this target protects"),
                "protected path",
            );
        }
    }
    if !secret_names {
        return None;
    }
    let below = path::relative_in("/", cwd_real, &real);
    if simple.split('/').chain(below.split('/')).any(looks_secret) {
        return problem(
            format!("the argument {value} names a file or folder that usually holds secrets"),
            "secret file",
        );
    }
    None
}

fn is_separator(c: char) -> bool {
    matches!(c, '=' | ':' | '@' | ',' | '+' | '%')
}

fn exists(p: &str) -> bool {
    lstat(p).is_ok()
}

/// True when a word is a path: it contains "/", or it, or a part of it after = : @ , + or %, starts with "." or names
/// an existing entry of the folder; the whole word is tested too (prod+creds). Other words, such as a search word, are
/// free.
pub fn is_path(word: &str, folder: &str) -> bool {
    if word.contains('/') {
        return true;
    }
    let named = |part: &str| part.starts_with('.') || (!part.is_empty() && exists(&path::join(&[folder, part])));
    named(word) || word.split(is_separator).any(named)
}

/// True when a name matches one part of a paths entry, where * stands for any characters, none included.
fn part_matches(pattern: &str, name: &str) -> bool {
    let (pattern, name): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut p, mut n, mut mark) = (0, 0, 0);
    let mut star = None;
    while n < name.len() {
        if pattern.get(p) == Some(&'*') {
            star = Some(p);
            mark = n;
            p += 1;
        } else if pattern.get(p) == Some(&name[n]) {
            p += 1;
            n += 1;
        } else if let Some(star) = star {
            p = star + 1;
            mark += 1;
            n = mark;
        } else {
            return false;
        }
    }
    pattern.iter().skip(p).all(|&c| c == '*')
}

/// True when a paths entry matches the parts of a path, or the parts of one of the folders above it: docs covers
/// docs/a.md, docs/* covers what lies below each entry of docs, ** stands for any number of parts and . for the folder.
/// A star matches names that start with a dot too.
pub fn covers<S: AsRef<str>>(entry: &str, parts: &[S], insensitive: bool) -> bool {
    let fold = |text: &str| if insensitive { js::lower(text) } else { text.to_owned() };
    let parts: Vec<String> = parts.iter().map(|p| fold(p.as_ref())).collect();
    // Which numbers of parts the segments so far can stand for.
    let mut reach = vec![false; parts.len() + 1];
    reach[0] = true;
    for segment in entry.split('/').filter(|s| !s.is_empty() && *s != ".") {
        let mut next = vec![false; parts.len() + 1];
        if segment == "**" {
            let mut any = false;
            for (k, place) in next.iter_mut().enumerate() {
                any |= reach[k];
                *place = any;
            }
        } else {
            let segment = fold(segment);
            for (j, part) in parts.iter().enumerate() {
                next[j + 1] = reach[j] && part_matches(&segment, part);
            }
        }
        reach = next;
    }
    reach.contains(&true)
}

/// The paths list of a session target, its texts only, or `None` when it has none.
pub fn paths_of(target: &Object) -> Option<Vec<String>> {
    let list = target.get("paths")?.as_array()?;
    Some(list.iter().filter_map(Value::as_str).map(str::to_owned).collect())
}

/// `None` when a value that passed `value_problem` lies inside `paths`, judged by its real path relative to the real
/// folder.
pub fn paths_problem(value: &str, allowed: &[String], scope: &LocalScope) -> Option<Problem> {
    let parts = scope.cwd_real.as_deref().and_then(|folder| {
        let real = realish(&path::join(&[folder, value]), &scope.platform)?;
        Some(
            path::relative_in("/", folder, &real)
                .split('/')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        )
    });
    let insensitive = paths::is_case_insensitive(&scope.platform);
    if parts.is_some_and(|parts| allowed.iter().any(|entry| covers(entry, &parts, insensitive))) {
        return None;
    }
    problem(
        format!(
            "the argument {value} is outside the paths this target allows: {}",
            allowed.join(", ")
        ),
        "outside paths",
    )
}

/// `value_problem`, worked out once for each value of a decision.
fn checked_value(value: &str, target: &Object, scope: &mut LocalScope) -> Option<Problem> {
    if let Some(known) = scope.checked.get(value) {
        return known.clone();
    }
    let found = value_problem(value, target, scope, true);
    scope.checked.insert(value.to_owned(), found.clone());
    found
}

/// `None` when every wildcard-matched argument is acceptable; `words` are those of the star and then of the rest.
pub fn wildcard_problem<'a>(
    words: impl IntoIterator<Item = &'a str>,
    target: &Object,
    scope: &mut LocalScope,
) -> Option<Problem> {
    for arg in words {
        if !is_plain(arg) {
            return problem(
                format!(
                    "the argument {arg} is not a plain name or path; a wildcard in a local rule only matches those. Flags and anything else must be written into the rule literally"
                ),
                "not a plain argument",
            );
        }
        if let Some(found) = checked_value(arg, target, scope) {
            return Some(found);
        }
    }
    None
}

/// The values that a word that a regex rule writes out can carry, after the word itself: for a short flag (-fx, not --)
/// every tail from its third character on, since -oout may be -o out; every part of the word cut at = : @ , + and %, as
/// `is_path` cuts it; and the text after each of those separators (--file=a=b opens a=b). An empty part is not a path
/// and is left out; "." is the folder itself.
pub fn written_values(word: &str) -> Vec<String> {
    let mut values = vec![word.to_owned()];
    if word.starts_with('-') && !word.starts_with("--") {
        values.extend((2..js::len(word)).map(|k| js::slice(word, k as i64, None)));
    }
    values.extend(word.split(is_separator).map(str::to_owned));
    values.extend(
        word.match_indices(is_separator)
            .map(|(at, _)| word[at + 1..].to_owned()),
    );
    let mut seen = HashSet::new();
    values.retain(|v| !v.is_empty() && seen.insert(v.clone()));
    values
}

/// `None` when every word that a regex rule writes out is acceptable. Such a word is named: it may hold any character
/// and any name, but the word and each value that it carries are still checked as paths, like a word that a wildcard
/// matched, but for the names that usually hold secrets. A value that starts with "~" is refused first: the check would
/// read it as a folder named ~, while a program may read it as the home folder.
pub fn written_problem(words: &[String], target: &Object, scope: &LocalScope) -> Option<Problem> {
    // The first value of a word is the word itself, so a word that is too long is refused by it: before the values are
    // made, which for a long word take the square of its length.
    let values = words.iter().flat_map(|word| {
        if word.len() > MAX_VALUE_BYTES {
            vec![word.clone()]
        } else {
            written_values(word)
        }
    });
    for value in values {
        if value.starts_with('~') {
            return problem(
                format!(
                    "the argument {value} starts with \"~\", which a program may read as your home folder: write the path out in full, or use a word rule"
                ),
                "home folder",
            );
        }
        if let Some(found) = value_problem(&value, target, scope, false) {
            return Some(found);
        }
    }
    None
}

/// `--?[A-Za-z0-9][A-Za-z0-9-]*`
fn is_simple_flag(arg: &str) -> bool {
    let Some(name) = arg.strip_prefix('-') else {
        return false;
    };
    let name = name.strip_prefix('-').unwrap_or(name);
    name.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The tails of a simple flag that name an entry in the folder or a protect entry: -oout may mean -o out.
fn glued_values(flag: &str, scope: &LocalScope, folder: &str) -> Vec<String> {
    (2..flag.len())
        .filter_map(|k| flag.get(k..))
        .filter(|tail| {
            let joined = path::join(&[folder, tail]);
            let guards = scope
                .guarded
                .iter()
                .any(|g| is_inside(g, &joined, true) || is_inside(&joined, g, true));
            guards || exists(&joined)
        })
        .map(str::to_owned)
        .collect()
}

/// `None` when an unlisted command may be sent to the reviewer. With paths, every value that is a path must also lie
/// inside them.
pub fn review_problem(tokens: &[String], target: &Object, scope: &mut LocalScope) -> Option<Problem> {
    let Some(cwd) = cwd_of(target).filter(|cwd| fs::metadata(cwd).is_ok_and(|m| m.is_dir())) else {
        return problem("this target's folder does not exist", "folder missing");
    };
    let allowed = paths_of(target);
    let program = tokens.first().map_or("undefined", String::as_str);
    let listed = target
        .get("programs")
        .and_then(Value::as_array)
        .is_some_and(|p| p.iter().any(|p| p == program));
    if !listed {
        return problem(
            format!("the program {program} is not one the reviewer may approve for this target"),
            "program not reviewable",
        );
    }
    for arg in tokens.iter().skip(1) {
        let values = if is_simple_flag(arg) {
            glued_values(arg, scope, &scope.cwd_real.clone().unwrap_or_else(|| cwd.to_owned()))
        } else if is_plain(arg) {
            vec![arg.clone()]
        } else {
            return problem(
                format!("the argument {arg} is neither a simple flag nor a plain name or path"),
                "not a plain argument",
            );
        };
        for value in values {
            let mut found = checked_value(&value, target, scope);
            if found.is_none()
                && let (Some(allowed), Some(folder)) = (&allowed, &scope.cwd_real)
                && is_path(&value, folder)
            {
                found = paths_problem(&value, allowed, scope);
            }
            if found.is_some() {
                return found;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests;
