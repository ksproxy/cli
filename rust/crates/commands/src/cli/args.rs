//! The words of the command line: `takeProject`, the arguments of `start`, `doctor` and `log`.

use ksp_base::paths::{self, PROJECT_DEFAULT, PROJECT_RULE};
use ksp_base::traits::Kinds;
use ksp_base::{Env, checks, js};
use ksp_inventory::portforward::FORWARD_KEY;
use ksp_wire::log_format::{Format, parse_log_format};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

pub(crate) const ALL_PROJECTS: &str = "--all-projects";
const ALL_AND_ONE: &str = "--all-projects and --project cannot be given together";
const LOG_FORMAT_NEEDS: &str = "a pattern or json";

/// Why the default cannot be used while an old project of that name is still there, or None.
pub(crate) fn old_default_refusal(env: &Env) -> Result<Option<String>, String> {
    let file = js::path::join(&[&paths::projects_dir(env)?, &format!("{PROJECT_DEFAULT}.json")]);
    let folder = js::path::join(&[&paths::root_state_dir(env)?, "p", PROJECT_DEFAULT]);
    let old = [file, folder].into_iter().find(|old| Path::new(old).exists());
    Ok(old.map(|old| {
        format!(
            "--project default now means inventory.json, but an old project named default is still here ({old}); rename it, for example to default-old, and update its agent configs"
        )
    }))
}

// `^(FLAG|...)(?:=(.*))?$`: the flag, and the value after "=". `.` takes no end of a line.
pub(crate) fn valued_flag<'a, 'f>(word: &'a str, flags: &[&'f str]) -> Option<(&'f str, Option<&'a str>)> {
    flags.iter().find_map(|flag| {
        let rest = word.strip_prefix(flag)?;
        if rest.is_empty() {
            return Some((*flag, None));
        }
        let value = rest.strip_prefix('=')?;
        (!value.contains(['\n', '\r', '\u{2028}', '\u{2029}'])).then_some((*flag, Some(value)))
    })
}

// An option that start and doctor had for the listener.
fn listener_flag(word: &str) -> Option<&'static str> {
    ["--listen", "--new-token", "--tls-cert", "--tls-key"]
        .into_iter()
        .find(|flag| {
            word.strip_prefix(flag)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
        })
}

/// `namesFlag`: `arg` as `--FLAG=a,b` or `--FLAG a,b` for one of `flags`, and its names; None when it is none of them.
/// `at` is past `arg`, and then past its value too.
pub(crate) fn names_flag(
    args: &[String],
    at: &mut usize,
    arg: &str,
    flags: &[&str],
) -> Result<Option<(String, Vec<String>)>, String> {
    let dashed: Vec<String> = flags.iter().map(|flag| format!("--{flag}")).collect();
    let dashed: Vec<&str> = dashed.iter().map(String::as_str).collect();
    let Some((flag, joined)) = valued_flag(arg, &dashed) else {
        return Ok(None);
    };
    let value = joined.or_else(|| {
        *at += 1;
        args.get(*at - 1).map(String::as_str)
    });
    let Some(value) = value else {
        return Err(format!("{flag} needs a comma-separated list of names"));
    };
    let names = value.split(',').map(js::trim).filter(|name| !name.is_empty());
    let key = flag.trim_start_matches('-').to_owned();
    Ok(Some((key, names.map(str::to_owned).collect())))
}

// One value of --extra-ca-file, as written and as an absolute path.
fn extra_ca_file(written: &str) -> Result<(String, String), String> {
    let path = checks::absolute_path(&written.into(), "--extra-ca-file").map_err(|error| error.0)?;
    let path = js::path::resolve(&[&path]).map_err(|error| js::system_error(&error, "uv_cwd", &[]))?;
    Ok((written.to_owned(), path))
}

fn set_log_format(format: &mut Option<Format>, value: &str) -> Result<(), String> {
    if format.is_some() {
        return Err("--log-format given twice".into());
    }
    *format = Some(parse_log_format(value)?);
    Ok(())
}

/// What `takeProject` is asked to take.
#[derive(Debug, Clone, Copy, Default)]
pub struct Take<'a> {
    /// Only the words before the first word that does not start with a dash (`check`).
    pub before_kind: bool,
    /// The value may be a list of names (`start`).
    pub list: bool,
    /// With it a given default is refused while an old project of that name is there.
    pub env: Option<&'a Env>,
    /// Say whether the flag was given (`list`, `reconnect`).
    pub named: bool,
    /// `--all-projects` is taken.
    pub all_projects: bool,
}

/// What `takeProject` took: the projects, and the other words.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Taken {
    /// None is the default.
    pub projects: Vec<Option<String>>,
    pub all_projects: bool,
    pub named: bool,
    pub rest: Vec<String>,
}

impl Taken {
    /// The one project of a command that takes no list.
    pub fn project(&self) -> Option<&str> {
        self.projects.first().and_then(Option::as_deref)
    }
}

/// `takeProject`.
pub fn take_project(args: &[String], take: Take<'_>) -> Result<Taken, String> {
    let mut projects = vec![None];
    let mut given = false;
    let mut every = false;
    let mut rest = Vec::new();
    let mut open = true;
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        if take.before_kind && !arg.starts_with('-') {
            open = false;
        }
        if open && arg == ALL_PROJECTS {
            if !take.all_projects {
                return Err(format!(
                    "{ALL_PROJECTS} works only with start, doctor, validate, portforward, expose, mcp and mcp-template"
                ));
            }
            if every {
                return Err(format!("{ALL_PROJECTS} given twice"));
            }
            if given {
                return Err(ALL_AND_ONE.into());
            }
            every = true;
            continue;
        }
        let joined = arg.strip_prefix("--project=");
        if !open || (arg != "--project" && joined.is_none()) {
            rest.push(arg.clone());
            continue;
        }
        if every {
            return Err(ALL_AND_ONE.into());
        }
        if given {
            return Err("--project given twice".into());
        }
        let value = joined.or_else(|| words.next().map(String::as_str));
        let Some(value) = value.filter(|value| !value.is_empty()) else {
            return Err("--project needs a project name".into());
        };
        let names: Vec<&str> = value.split(',').collect();
        if names.len() > 1 && !take.list {
            return Err("a list of projects works only with start".into());
        }
        if !names.iter().all(|name| paths::is_project_name(name)) {
            return Err(PROJECT_RULE.into());
        }
        let mut seen = HashSet::new();
        if let Some(twice) = names.iter().find(|name| !seen.insert(**name)) {
            return Err(format!("--project names {twice} twice"));
        }
        if names.contains(&PROJECT_DEFAULT)
            && let Some(env) = take.env
            && let Some(refusal) = old_default_refusal(env)?
        {
            return Err(refusal);
        }
        given = true;
        projects = names
            .iter()
            .map(|name| (*name != PROJECT_DEFAULT).then(|| (*name).to_owned()))
            .collect();
    }
    if every {
        projects.clear();
    }
    Ok(Taken {
        projects,
        all_projects: every,
        named: take.named && given,
        rest,
    })
}

/// The arguments of `start` and `doctor`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StartArgs {
    /// The names of each flag of names that was given, by flag.
    pub named: BTreeMap<String, Vec<String>>,
    pub all: bool,
    pub verbose: bool,
    pub web: bool,
    pub interactive: bool,
    pub log_format: Option<Format>,
    /// The target names of `doctor`.
    pub names: Vec<String>,
    /// `--extra-ca-file`: as written, and as a path.
    pub extra_ca_files: Vec<(String, String)>,
}

/// Why the arguments of `start` or `doctor` are not taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotTaken {
    /// The options of the listener that the line has, in its order: they moved to `expose`.
    Moved(Vec<String>),
    /// A usage error.
    Error(String),
}

/// `parseStartArgs`; `doctor` says which of the two it is, `several` that there is more than one project.
pub fn parse_start_args(args: &[String], kinds: &Kinds, several: bool, doctor: bool) -> Result<StartArgs, NotTaken> {
    let command = if doctor { "doctor" } else { "start" };
    let mut flags: Vec<&str> = kinds.flagged().filter_map(|kind| kind.names().flag).collect();
    if !doctor {
        flags.push(FORWARD_KEY);
    }
    let error = |text: String| Err(NotTaken::Error(text));
    let mut taken = StartArgs::default();
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        at += 1;
        match arg.as_str() {
            "--all" => taken.all = true,
            "-v" | "--verbose" => taken.verbose = true,
            "--view" if !doctor => taken.web = true,
            "--interactive" | "-i" if !doctor => taken.interactive = true,
            _ if listener_flag(arg).is_some() => {
                // Nothing more of the line is read but its other options of the listener.
                let rest = args.iter().skip(at - 1);
                let moved = rest.filter_map(|word| listener_flag(word).map(str::to_owned));
                return Err(NotTaken::Moved(moved.collect()));
            }
            _ => {
                if let Some((flag, joined)) = valued_flag(arg, &["--extra-ca-file", "--log-format"]) {
                    if flag == "--log-format" && doctor {
                        return error(format!("unknown option for doctor: {arg}"));
                    }
                    let value = joined.or_else(|| {
                        at += 1;
                        args.get(at - 1).map(String::as_str)
                    });
                    let Some(value) = value.filter(|value| !value.is_empty()) else {
                        let needs = if flag == "--log-format" {
                            LOG_FORMAT_NEEDS
                        } else {
                            "a path"
                        };
                        return error(format!("{flag} needs {needs}"));
                    };
                    if flag == "--extra-ca-file" {
                        taken
                            .extra_ca_files
                            .push(extra_ca_file(value).map_err(NotTaken::Error)?);
                    } else {
                        set_log_format(&mut taken.log_format, value).map_err(NotTaken::Error)?;
                    }
                    continue;
                }
                if let Some((key, names)) = names_flag(args, &mut at, arg, &flags).map_err(NotTaken::Error)? {
                    taken.named.entry(key).or_default().extend(names);
                } else if doctor && !arg.starts_with('-') {
                    taken.names.push(arg.clone());
                } else {
                    return error(format!("unknown option for {command}: {arg}"));
                }
            }
        }
    }
    if taken.interactive && taken.log_format.is_some() {
        return error("--interactive cannot be used with --log-format".into());
    }
    if several && let Some(flag) = flags.iter().find(|flag| taken.named.contains_key(**flag)) {
        return error(format!(
            "--{flag} names targets of one project; use it with a single --project"
        ));
    }
    if several && !taken.names.is_empty() {
        return error("target names belong to one project; use them with a single --project".into());
    }
    Ok(taken)
}

/// The arguments of `log`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogArgs {
    pub count: usize,
    pub denied: bool,
    pub json: bool,
    pub from: Option<String>,
    pub format: Option<Format>,
}

/// `parseLogArgs`.
pub fn parse_log_args(args: &[String]) -> Result<LogArgs, String> {
    let mut taken = LogArgs {
        count: 50,
        denied: false,
        json: false,
        from: None,
        format: None,
    };
    let number = || "-n needs a number from 1 to 5000".to_owned();
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        if let Some((_, joined)) = valued_flag(arg, &["--log-format"]) {
            let value = joined.or_else(|| words.next().map(String::as_str));
            let Some(value) = value.filter(|value| !value.is_empty()) else {
                return Err(format!("--log-format needs {LOG_FORMAT_NEEDS}"));
            };
            set_log_format(&mut taken.format, value)?;
            continue;
        }
        match arg.as_str() {
            "--denied" => taken.denied = true,
            "--json" => taken.json = true,
            "--from" => taken.from = Some(words.next().ok_or("--from needs an address")?.clone()),
            "-n" => {
                let value = words.next().ok_or_else(number)?;
                if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(number());
                }
                // A number too large for the machine is too large for the log too.
                let count = value.parse().ok().filter(|count| (1..=5000).contains(count));
                taken.count = count.ok_or_else(number)?;
            }
            _ => return Err(format!("unknown option for log: {arg}")),
        }
    }
    if taken.json && taken.format.is_some() {
        return Err("--json and --log-format cannot be used together".into());
    }
    if taken.format == Some(Format::Json) {
        taken.json = true;
        taken.format = None;
    }
    Ok(taken)
}

// The cases of test/cli.test.js, cli-inproc.test.js and local-cli.test.js about the arguments that are handed to
// `start`; what `start` does with the names is the part start.
#[cfg(test)]
mod tests {
    use super::*;

    fn read(words: &[&str], doctor: bool) -> Result<StartArgs, NotTaken> {
        let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
        parse_start_args(&words, &ksp_kinds::all(), false, doctor)
    }

    fn named(taken: &StartArgs) -> Vec<(&str, Vec<&str>)> {
        let names = taken.named.iter();
        names
            .map(|(flag, names)| (flag.as_str(), names.iter().map(String::as_str).collect()))
            .collect()
    }

    #[test]
    fn v_and_verbose_are_options_of_start() {
        for flag in ["-v", "--verbose"] {
            let taken = read(&[flag, "--ssh", "nope"], false).unwrap();
            assert!(taken.verbose);
            assert_eq!(named(&taken), [("ssh", vec!["nope"])]);
        }
    }

    #[test]
    fn the_lists_of_a_flag_are_merged_and_trimmed() {
        let taken = read(&["--ssh", "web1, nope", "--ssh=other"], false).unwrap();
        assert_eq!(named(&taken), [("ssh", vec!["web1", "nope", "other"])]);
        let taken = read(&["--kube=lab", "--kube", "ghost", "--portforward", "db,,"], false).unwrap();
        assert_eq!(
            named(&taken),
            [("kube", vec!["lab", "ghost"]), ("portforward", vec!["db"])]
        );
        let taken = read(&["--local", "infra, nope", "--local=other"], false).unwrap();
        assert_eq!(named(&taken), [("local", vec!["infra", "nope", "other"])]);
        let taken = read(&["-v", "--verbose", "--all", "--view", "-i"], false).unwrap();
        assert!(taken.all && taken.verbose && taken.web && taken.interactive);
        let missing = NotTaken::Error("--local needs a comma-separated list of names".into());
        assert_eq!(read(&["--local"], false), Err(missing));
    }
}
