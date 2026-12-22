//! The programs list of a local target with paths (src/kinds/local/scope.js): the programs the owner lets run with any
//! arguments, inside those paths. What that list adds to the checks of folder.js: the options it refuses (a rule of
//! allow, tried first, can name them), which arguments are paths, and the programs that can act as the owner.

use ksp_base::local_folder::{LocalScope, Problem, is_path, paths_problem, plain_values, value_problem};
use ksp_base::{Object, js};
use serde_json::Value;

/// A program of the list: a bare name of letters, digits and _ . + -, not starting with "-", never a path.
pub(crate) fn is_bare_program(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('-') && name.chars().all(|c| c.is_ascii_alphanumeric() || "_.+-".contains(c))
}

/// Programs that can act as the owner: run other code or programs, reach the network, read other processes or the
/// owner's data, use the owner's saved logins, or unpack an archive whose members can have absolute names or be links
/// that point anywhere. Listing one is allowed; start and check warn about it.
const ACTING_PROGRAMS: &[&str] = &[
    // shells
    "sh",
    "bash",
    "rbash",
    "zsh",
    "dash",
    "ksh",
    "mksh",
    "fish",
    "csh",
    "tcsh",
    "pwsh",
    "busybox",
    "toybox",
    // interpreters
    "node",
    "nodejs",
    "deno",
    "bun",
    "ruby",
    "irb",
    "erb",
    "tclsh",
    "wish",
    "expect",
    "osascript",
    "awk",
    "gawk",
    "mawk",
    "nawk",
    "r",
    "rscript",
    "julia",
    "java",
    "jshell",
    "groovy",
    "scala",
    "kotlin",
    "swift",
    "dotnet",
    "ghci",
    "runghc",
    "erl",
    "elixir",
    "iex",
    "guile",
    "racket",
    "sbcl",
    "m4",
    "dc",
    "sqlite3",
    "duckdb",
    // runners
    "env",
    "xargs",
    "exec",
    "command",
    "nohup",
    "nice",
    "timeout",
    "time",
    "watch",
    "stdbuf",
    "setsid",
    "script",
    "parallel",
    "flock",
    "taskset",
    "ionice",
    "chrt",
    "caffeinate",
    "arch",
    "sandbox-exec",
    "open",
    "xdg-open",
    "xcrun",
    "tmux",
    "screen",
    "entr",
    "ssh-agent",
    "crontab",
    "at",
    "batch",
    "launchctl",
    "systemctl",
    "systemd-run",
    "taskpolicy",
    "lockf",
    "prlimit",
    "shortcuts",
    "automator",
    // privileges
    "sudo",
    "doas",
    "su",
    "pkexec",
    "chroot",
    "unshare",
    "nsenter",
    "runuser",
    "setpriv",
    "capsh",
    "sg",
    "newgrp",
    "fakeroot",
    // network
    "curl",
    "wget",
    "nc",
    "ncat",
    "netcat",
    "socat",
    "ssh",
    "scp",
    "sftp",
    "rsync",
    "ftp",
    "lftp",
    "telnet",
    "openssl",
    "http",
    "xh",
    "aria2c",
    "rclone",
    "dig",
    "nslookup",
    "host",
    "mail",
    "mailx",
    "sendmail",
    "mutt",
    "psql",
    "mysql",
    "mongosh",
    "redis-cli",
    "pg_dump",
    "pg_dumpall",
    "mysqldump",
    // editors
    "vi",
    "vim",
    "nvim",
    "view",
    "ex",
    "ed",
    "nano",
    "pico",
    "emacs",
    "mg",
    "micro",
    "code",
    "less",
    "more",
    "most",
    "man",
    // debuggers
    "lldb",
    "gdb",
    "strace",
    "ltrace",
    "dtrace",
    "dtruss",
    "valgrind",
    "perf",
    // builders
    "make",
    "cmake",
    "ninja",
    "bazel",
    "meson",
    "scons",
    "gradle",
    "mvn",
    "ant",
    "rake",
    "cargo",
    "go",
    "cc",
    "gcc",
    "g++",
    "c++",
    "clang",
    "clang++",
    "javac",
    "xcodebuild",
    // packages
    "npm",
    "npx",
    "yarn",
    "pnpm",
    "corepack",
    "uv",
    "uvx",
    "poetry",
    "conda",
    "mamba",
    "gem",
    "bundle",
    "bundler",
    "composer",
    "rustup",
    "brew",
    "port",
    "apt",
    "apt-get",
    "dpkg",
    "yum",
    "dnf",
    "rpm",
    "apk",
    "pacman",
    "nix",
    "nix-env",
    "nix-shell",
    "snap",
    "flatpak",
    "asdf",
    "mise",
    // documents
    "pandoc",
    "latexmk",
    "tex",
    "latex",
    "pdftex",
    "pdflatex",
    "xetex",
    "xelatex",
    "luatex",
    "lualatex",
    "groff",
    "troff",
    "nroff",
    // archives
    "tar",
    "unzip",
    "zip",
    "cpio",
    "pax",
    "ditto",
    // accounts
    "ps",
    "pgrep",
    "pkill",
    "kill",
    "killall",
    "lsof",
    "top",
    "htop",
    "security",
    "defaults",
    "pbpaste",
    "pbcopy",
    "log",
    "dscl",
    "gpg",
    "ssh-add",
    "op",
    "vault",
    "pass",
    "gh",
    "glab",
    "aws",
    "gcloud",
    "gsutil",
    "az",
    "doctl",
    "heroku",
    "flyctl",
    "vercel",
    "terraform",
    "pulumi",
    "ansible",
    "helm",
    "kubectl",
    "docker",
    "podman",
    "nerdctl",
    "minikube",
    "git",
    "svn",
    "hg",
    "ksproxy",
    "ssh-keygen",
    "oc",
    "k9s",
    "stern",
    "kubectx",
    "kubens",
    "argocd",
    "flux",
    "istioctl",
    "docker-compose",
    "aws-vault",
    "sops",
    "bw",
    "tofu",
    "terragrunt",
    "ansible-playbook",
    "mdfind",
    "screencapture",
];

/// A program whose name starts with one of these words can act as the owner too: python3, perl5.34, php8.2, luajit.
const ACTING_PREFIXES: [&str; 5] = ["python", "perl", "php", "lua", "pip"];

/// The options that run code or reach outside paths and cwd, refused for a listed program.
pub(crate) struct Options {
    pub(crate) program: &'static str,
    /// A whole word.
    pub(crate) exact: &'static [&'static str],
    /// A long option, also shortened, since GNU programs accept any start of one.
    pub(crate) long: &'static [&'static str],
    /// The exact options of the same program that only share a start with one of `long`.
    kept: &'static [&'static str],
    /// Letters inside a group of short flags (-xIf).
    pub(crate) short: &'static [&'static str],
    /// `short` also in the first argument without a dash (tar xIf).
    old_style: bool,
    /// Every argument that holds ":", which the program can read as a remote archive (HOST:FILE).
    pub(crate) colon: bool,
}

const NONE: Options = Options {
    program: "",
    exact: &[],
    long: &[],
    kept: &[],
    short: &[],
    old_style: false,
    colon: false,
};

pub(crate) const REFUSED_OPTIONS: [Options; 11] = [
    Options {
        program: "find",
        exact: &["-exec", "-execdir", "-ok", "-okdir"],
        ..NONE
    },
    Options {
        program: "tar",
        long: &[
            "--to-command",
            "--use-compress-program",
            "--checkpoint-action",
            "--info-script",
            "--new-volume-script",
            "--rsh-command",
            "--rmt-command",
            "--absolute-names",
            "--absolute-paths",
            "--directory",
            "--cd",
            "--files-from",
            "--insecure",
        ],
        kept: &["--checkpoint", "--file"],
        short: &["I", "F", "P", "C", "T"],
        old_style: true,
        colon: true,
        ..NONE
    },
    Options {
        program: "cpio",
        long: &["--insecure", "--rsh-command"],
        colon: true,
        ..NONE
    },
    Options {
        program: "pax",
        colon: true,
        ..NONE
    },
    Options {
        program: "zip",
        long: &["--unzip-command"],
        short: &["TT"],
        ..NONE
    },
    Options {
        program: "unzip",
        short: &[":"],
        ..NONE
    },
    Options {
        program: "sort",
        long: &["--compress-program"],
        ..NONE
    },
    Options {
        program: "split",
        long: &["--filter"],
        ..NONE
    },
    Options {
        program: "install",
        long: &["--strip-program"],
        kept: &["--strip"],
        ..NONE
    },
    Options {
        program: "sdiff",
        long: &["--diff-program"],
        ..NONE
    },
    Options {
        program: "diff3",
        long: &["--diff-program"],
        ..NONE
    },
];

/// Programs whose leading g belongs to their name: gzip is no GNU build of zip, nor gunzip of unzip.
const OWN_G: [&str; 2] = ["gzip", "gunzip"];

/// The names a program is compared by: its base name in lower case, and its stem, the base name cut at the first dot
/// without a version at its end; each also without a leading g, gnu or bsd (gsed, gnutar, bsdtar).
pub fn program_names(program: &str) -> Vec<String> {
    let base = js::lower(&js::path::basename(program, None));
    let stem = base
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(|c: char| c.is_ascii_digit() || c == '_' || c == '-')
        .to_owned();
    let prefixes: &[&str] = if OWN_G.contains(&stem.as_str()) {
        &[]
    } else {
        &["g", "gnu", "bsd"]
    };
    let mut names: Vec<String> = Vec::new();
    let mut add = |name: &str| {
        if !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
    };
    for word in [&base, &stem] {
        add(word);
        for prefix in prefixes {
            if let Some(rest) = word.strip_prefix(prefix).filter(|rest| !rest.is_empty()) {
                add(rest);
            }
        }
    }
    names
}

fn acting_name(name: &str) -> bool {
    ACTING_PROGRAMS.contains(&name) || ACTING_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// The programs of a list that can act as the owner, as the list writes them: a program acts when one of its
/// `program_names`, or the part of one before its first "-", does (docker-compose is docker).
pub fn acting_programs(programs: &[String]) -> Vec<String> {
    let acting = |name: &String| acting_name(name) || acting_name(name.split('-').next().unwrap_or_default());
    let acts = |program: &&String| program_names(program).iter().any(acting);
    programs.iter().filter(acts).cloned().collect()
}

/// The programs list of a session target, its bare names only: empty without a list of paths that is not empty.
pub fn programs_of(target: &Object, paths: Option<&[String]>) -> Vec<String> {
    if paths.is_none_or(<[String]>::is_empty) {
        return Vec::new();
    }
    let listed = target.get("listedPrograms").and_then(Value::as_array);
    listed
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|name| is_bare_program(name))
        .map(str::to_owned)
        .collect()
}

/// Whether `arg` is one of the long options, or a start of one that is at least three characters long (--x), unless
/// it is an exact option of the program that only shares that start (tar --checkpoint).
fn long_option(arg: &str, rules: &Options) -> bool {
    if !arg.starts_with("--") || js::len(arg) < 3 {
        return false;
    }
    let name = arg.split('=').next().unwrap_or_default();
    !rules.kept.contains(&name) && rules.long.iter().any(|option| option.starts_with(name))
}

fn option_refused(rules: &Options, arg: &str, index: usize) -> bool {
    if rules.exact.contains(&arg) || long_option(arg, rules) {
        return true;
    }
    let group = if arg.starts_with('-') {
        !arg.starts_with("--")
    } else {
        rules.old_style && index == 0
    };
    group && rules.short.iter().any(|letters| arg.contains(letters))
}

/// The scripts sed would run, read once as GNU sed and once as BSD sed read their arguments, or None when a script
/// comes from a file (-f or --file), which cannot be checked. A script is None when sed would find none.
pub fn sed_scripts(args: &[String]) -> Option<Vec<Option<String>>> {
    let mut scripts = Vec::new();
    for bsd in [false, true] {
        let mut operands: Vec<&String> = Vec::new();
        let mut given = false;
        let mut options = true;
        let mut rest_of = args.iter();
        while let Some(arg) = rest_of.next() {
            if !options || !arg.starts_with('-') || arg == "-" {
                operands.push(arg);
                if bsd {
                    options = false;
                }
            } else if arg == "--" {
                options = false;
            } else if let Some(long) = arg.strip_prefix("--") {
                let (name, value) = match long.split_once('=') {
                    Some((name, value)) => (name, Some(value)),
                    None => (long, None),
                };
                if "file".starts_with(name) {
                    return None;
                }
                if "expression".starts_with(name) {
                    scripts.push(value.map(str::to_owned).or_else(|| rest_of.next().cloned()));
                    given = true;
                } else if "line-length".starts_with(name) && value.is_none() {
                    rest_of.next();
                }
            } else {
                let mut letters = arg.chars();
                letters.next();
                while let Some(letter) = letters.next() {
                    let rest = letters.as_str();
                    if letter == 'f' {
                        return None;
                    }
                    if letter == 'e' {
                        scripts.push(if rest.is_empty() {
                            rest_of.next().cloned()
                        } else {
                            Some(rest.to_owned())
                        });
                        given = true;
                        break;
                    }
                    // A value follows: -l N for GNU, -i EXT and -I EXT for BSD; GNU reads only a glued suffix after -i.
                    let takes_value = if bsd {
                        letter == 'i' || letter == 'I'
                    } else {
                        letter == 'l'
                    };
                    if takes_value {
                        if rest.is_empty() {
                            rest_of.next();
                        }
                        break;
                    }
                    if letter == 'i' {
                        break;
                    }
                }
            }
        }
        if !given {
            scripts.push(operands.first().map(|s| (*s).clone()));
        }
    }
    Some(scripts)
}

/// A script without its address: line numbers, commas, plus signs and /regex/ with I or M after it. A word holds no
/// space, backslash, ";" or "!", so it is one command.
fn after_address(script: &str) -> &str {
    let mut rest = script;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == ',' || c == '+');
        match rest.strip_prefix('/').and_then(|r| r.split_once('/')) {
            Some((_, after)) => rest = after.trim_start_matches(['I', 'M']),
            None => return rest,
        }
    }
}

/// True when one sed script runs a command, or writes or reads a file of its own: the commands e, w, W, r and R, and
/// an s command with the flag e or w.
pub fn sed_script_refused(script: Option<&str>) -> bool {
    let Some(script) = script else { return false };
    let command = after_address(script);
    if !command.starts_with('s') {
        return command.starts_with(['e', 'w', 'W', 'r', 'R']);
    }
    // In UTF-16 units, as the delimiter is one.
    let units: Vec<u16> = command.encode_utf16().collect();
    let Some((&delimiter, body)) = units.get(1..).and_then(<[u16]>::split_first) else {
        return false;
    };
    body.split(|&u| u == delimiter)
        .skip(2)
        .flatten()
        .any(|&u| u == u16::from(b'e') || u == u16::from(b'w'))
}

fn problem(reason: String, short: &str) -> Problem {
    Problem {
        reason,
        short: short.into(),
    }
}

fn sed_problem(args: &[String]) -> Option<Problem> {
    let Some(scripts) = sed_scripts(args) else {
        return Some(problem(
            "a sed script read from a file cannot be checked, so -f and --file are refused: no rule of this target names it"
                .into(),
            "sed script refused",
        ));
    };
    let script = scripts.iter().flatten().find(|s| sed_script_refused(Some(s)))?;
    Some(problem(
        format!(
            "the sed script {script} runs a command, or writes or reads a file of its own: no rule of this target names it"
        ),
        "sed script refused",
    ))
}

/// None when no option of the program runs code or reaches outside.
fn option_problem(program: &str, args: &[String]) -> Option<Problem> {
    let names = program_names(program);
    let named = |wanted: &str| names.iter().any(|n| n == wanted);
    if named("sed") {
        return sed_problem(args);
    }
    let rules = REFUSED_OPTIONS.iter().find(|r| named(r.program))?;
    let refused = args.iter().enumerate().find(|(i, arg)| option_refused(rules, arg, *i));
    if let Some((_, refused)) = refused {
        return Some(problem(
            format!(
                "the option {refused} of {program} can run other code or reach outside the paths: no rule of this target names it"
            ),
            "option refused",
        ));
    }
    let remote = args.iter().find(|arg| rules.colon && arg.contains(':'))?;
    Some(problem(
        format!(
            "the argument {remote} holds \":\", which {program} can read as a remote archive (HOST:FILE): no rule of this target names it"
        ),
        "remote archive",
    ))
}

/// The words of one argument that may name a path: the argument itself; for a long flag the value after "="; for a
/// short flag every tail after its first letter, since -oout may be -o out.
pub fn argument_values(arg: &str) -> Vec<String> {
    if !arg.starts_with('-') {
        return vec![arg.to_owned()];
    }
    if arg.starts_with("--") {
        return arg
            .split_once('=')
            .map(|(_, value)| value.to_owned())
            .into_iter()
            .collect();
    }
    (2..js::len(arg))
        .map(|k| js::slice(arg, i64::try_from(k).unwrap_or(i64::MAX), None))
        .collect()
}

/// None when every argument of a listed rule's wildcards that is a path lies inside paths, or when there are no paths.
pub(crate) fn listed_paths_problem(args: &[String], paths: Option<&[String]>, scope: &LocalScope) -> Option<Problem> {
    let paths = paths?;
    args.iter()
        .filter(|arg| is_path(arg, cwd_real(scope)))
        .find_map(|arg| paths_problem(arg, paths, scope))
}

/// One path of a listed program's command: a plain relative path, then the checks of a wildcard argument, then paths.
fn path_problem(value: &str, paths: &[String], target: &Object, scope: &LocalScope) -> Option<Problem> {
    if plain_values(value).is_none() {
        return Some(problem(
            format!(
                "the argument {value} is not a plain relative path: a path is made of letters, digits and _ . / - and does not start with / or -"
            ),
            "not a plain path",
        ));
    }
    value_problem(value, target, scope, true).or_else(|| paths_problem(value, paths, scope))
}

/// None when a listed program may run with these words: its options, then every path. A word after "--" is checked
/// whole and also as a flag would be, since "--" may be the value of the flag before it (sort -T -- -onotes). The
/// caller has found the program word in the programs list.
pub(crate) fn programs_problem(
    tokens: &[String],
    paths: &[String],
    target: &Object,
    scope: &LocalScope,
) -> Option<Problem> {
    let (program, args) = tokens.split_first()?;
    if let Some(first) = option_problem(program, args) {
        return Some(first);
    }
    let mut options = true;
    for arg in args {
        if options && arg == "--" {
            options = false;
            continue;
        }
        let mut values = argument_values(arg);
        if !options && !values.contains(arg) {
            values.insert(0, arg.clone());
        }
        let found = values
            .iter()
            .filter(|value| is_path(value, cwd_real(scope)))
            .find_map(|value| path_problem(value, paths, target, scope));
        if found.is_some() {
            return found;
        }
    }
    None
}

/// The real folder of the target; a folder that cannot be resolved has no entry to name.
fn cwd_real(scope: &LocalScope) -> &str {
    scope.cwd_real.as_deref().unwrap_or_default()
}

#[cfg(test)]
mod tests;
