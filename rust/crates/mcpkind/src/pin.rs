//! src/kinds/mcp/pin.js: the pinned-version check of the command of a local MCP server.
//!
//! A program that downloads and runs a package at every start must name an exact version or an image tag other than
//! latest. Each runner has a table of the options it knows; an option it does not know is refused.

use ksp_base::js;

const NPM_HINT: &str = "write the package as name@1.2.3 or @scope/name@1.2.3";
const UVX_HINT: &str = "write name@1.2.3, or --from 'name==1.2.3' and the command";
const PIPX_HINT: &str = "write --spec name==1.2.3 and the command, or name==1.2.3";
const IMAGE_HINT: &str = "write the image with a tag other than latest (name:1.2.3) or a digest (name@sha256:...)";

/// Not empty, and each character passes.
fn all(text: &str, allowed: impl Fn(u8) -> bool) -> bool {
    !text.is_empty() && text.bytes().all(allowed)
}

fn digits(text: &str) -> bool {
    all(text, |b| b.is_ascii_digit())
}

/// `[0-9A-Za-z.-]+`.
fn suffix(text: &str) -> bool {
    all(text, |b| b.is_ascii_alphanumeric() || b".-".contains(&b))
}

fn three_numbers(text: &str) -> bool {
    text.split('.').count() == 3 && text.split('.').all(digits)
}

fn semver(text: &str) -> bool {
    let (text, build) = match text.split_once('+') {
        Some((text, build)) => (text, Some(build)),
        None => (text, None),
    };
    let (core, pre) = match text.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (text, None),
    };
    three_numbers(core) && pre.is_none_or(suffix) && build.is_none_or(suffix)
}

/// `name` or `@scope/name`, each part a letter or digit first.
fn npm_name(text: &str) -> bool {
    let part = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_alphanumeric())
            && all(part, |b| b.is_ascii_alphanumeric() || b"._~-".contains(&b))
    };
    match text.strip_prefix('@') {
        Some(scoped) => scoped
            .split_once('/')
            .is_some_and(|(scope, name)| part(scope) && part(name)),
        None => part(text),
    }
}

fn pinned_npm(spec: &str) -> bool {
    spec.rsplit_once('@')
        .is_some_and(|(name, version)| npm_name(name) && semver(version))
}

/// A Python package name, with its extras.
fn python_name(text: &str) -> bool {
    let (name, extras) = match text.split_once('[') {
        Some((name, extras)) => (name, Some(extras)),
        None => (text, None),
    };
    let edge = |c: char| c.is_ascii_alphanumeric();
    name.starts_with(edge)
        && name.ends_with(edge)
        && all(name, |b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && extras.is_none_or(|extras| {
            let inside = extras.strip_suffix(']');
            inside.is_some_and(|inside| all(inside, |b| b.is_ascii_alphanumeric() || b"._,-".contains(&b)))
        })
}

/// `\d+(?:\.\d+)*(?:(?:a|b|rc)\d+)?(?:\.post\d+)?(?:\.dev\d+)?`.
fn python_version(text: &str) -> bool {
    let cut = |text: &'_ str, mark: &str| -> Option<String> {
        match text.rfind(mark) {
            Some(at) if digits(text.get(at + mark.len()..).unwrap_or_default()) => text.get(..at).map(str::to_owned),
            _ => None,
        }
    };
    let text = cut(text, ".dev").unwrap_or_else(|| text.to_owned());
    let text = cut(&text, ".post").unwrap_or(text);
    let text = ["rc", "a", "b"]
        .iter()
        .find_map(|mark| cut(&text, mark))
        .unwrap_or(text);
    !text.is_empty() && text.split('.').all(digits)
}

/// `name==1.2.3`.
fn exact_python(spec: &str) -> bool {
    spec.split_once("==")
        .is_some_and(|(name, version)| python_name(name) && python_version(version))
}

/// `name@1.2.3`.
fn at_python(spec: &str) -> bool {
    spec.rsplit_once('@')
        .is_some_and(|(name, version)| python_name(name) && python_version(version))
}

fn pinned_python(spec: &str) -> bool {
    exact_python(spec) || at_python(spec)
}

/// The options of a runner. `values` take a value, as the next word or after "=" of a long one; `flags` take none;
/// `refused` are never accepted; `specs` are the value options whose value is a package that must be pinned.
struct Table {
    values: &'static [&'static str],
    flags: &'static [&'static str],
    refused: &'static [(&'static str, &'static str)],
    specs: &'static [&'static str],
}

const SHELL: &str = "runs a shell command";
const NPX: Table = Table {
    values: &["-p", "--package"],
    flags: &["-y", "--yes", "--no", "-q", "--quiet"],
    refused: &[("-c", SHELL), ("--call", SHELL)],
    specs: &["-p", "--package"],
};
const BUNX: Table = Table {
    values: &["-p", "--package"],
    flags: &["--bun", "--silent", "--verbose", "--no-install"],
    refused: &[],
    specs: &["-p", "--package"],
};
const UVX: Table = Table {
    values: &["--from", "--with", "--python", "-p", "--exclude-newer"],
    flags: &[
        "--isolated",
        "--no-cache",
        "-n",
        "--quiet",
        "-q",
        "--verbose",
        "-v",
        "--offline",
        "--refresh",
        "--no-progress",
        "--native-tls",
    ],
    refused: &[
        (
            "--with-requirements",
            "reads its packages from a file, which ksproxy cannot check",
        ),
        (
            "--with-editable",
            "runs a package from a folder, which ksproxy cannot check",
        ),
    ],
    specs: &["--from", "--with"],
};
const PIPX_RUN: Table = Table {
    values: &["--spec", "--python"],
    flags: &[
        "--no-cache",
        "--verbose",
        "-v",
        "--quiet",
        "-q",
        "--system-site-packages",
    ],
    refused: &[("--pip-args", "passes options to pip, which ksproxy cannot check")],
    specs: &["--spec"],
};
const BACKGROUND: &str = "runs the server in the background, away from ksproxy";
const TERMINAL: &str = "gives the server a terminal, which breaks its messages";
const CONTAINER_RUN: Table = Table {
    values: &[
        "-e",
        "--env",
        "--env-file",
        "-v",
        "--volume",
        "--mount",
        "--name",
        "--network",
        "--net",
        "-w",
        "--workdir",
        "-u",
        "--user",
        "--entrypoint",
        "--platform",
        "--pull",
        "-m",
        "--memory",
        "--cpus",
        "-l",
        "--label",
        "--add-host",
        "--cap-add",
        "--cap-drop",
        "--security-opt",
        "--tmpfs",
        "-h",
        "--hostname",
        "--dns",
        "--ulimit",
        "--shm-size",
        "--log-driver",
        "--log-opt",
        "--userns",
        "--pids-limit",
    ],
    flags: &[
        "-i",
        "--interactive",
        "--rm",
        "--init",
        "--read-only",
        "-q",
        "--quiet",
        "--privileged",
        "--no-healthcheck",
    ],
    refused: &[
        ("-t", TERMINAL),
        ("--tty", TERMINAL),
        ("-d", BACKGROUND),
        ("--detach", BACKGROUND),
    ],
    specs: &[],
};

struct Read<'a> {
    options: Vec<(&'a str, Option<&'a str>)>,
    positional: Option<&'a str>,
}

impl Read<'_> {
    fn has(&self, names: &[&str]) -> bool {
        self.options.iter().any(|(name, _)| names.contains(name))
    }
}

/// The options of a runner, up to the first word that is not one, or after "--".
fn read_options<'a>(words: &'a [String], table: &Table, runner: &str) -> Result<Read<'a>, String> {
    let mut options = Vec::new();
    let mut words = words.iter().map(String::as_str);
    let mut positional = None;
    while let Some(word) = words.next() {
        if word == "--" {
            positional = words.next();
            break;
        }
        if !word.starts_with('-') || word == "-" {
            positional = Some(word);
            break;
        }
        let split = word.starts_with("--").then(|| word.split_once('=')).flatten();
        let name = split.map_or(word, |(name, _)| name);
        if let Some((_, why)) = table.refused.iter().find(|(refused, _)| *refused == name) {
            return Err(format!("{runner} {name} {why}"));
        }
        if table.values.contains(&name) {
            let value = split.map(|(_, value)| value).or_else(|| words.next());
            let Some(value) = value else {
                return Err(format!("{runner} {name} needs a value"));
            };
            options.push((name, Some(value)));
        } else if table.flags.contains(&name) && split.is_none() {
            options.push((name, None));
        } else {
            return Err(format!(
                "ksproxy does not know the option {word} of {runner}; it reads every option so that nothing unpinned runs"
            ));
        }
    }
    Ok(Read { options, positional })
}

/// The first value of an option that names a package and is not pinned.
fn unpinned_spec<'a>(read: &Read<'a>, table: &Table, pinned: fn(&str) -> bool) -> Option<(&'a str, &'a str)> {
    let specs = read.options.iter().filter(|(name, _)| table.specs.contains(name));
    specs
        .filter_map(|(name, value)| Some((*name, (*value)?)))
        .find(|(_, value)| !pinned(value))
}

/// npx and bunx.
fn npm_runner(words: &[String], table: &Table, runner: &str) -> Result<(), String> {
    let read = read_options(words, table, runner)?;
    if let Some((name, value)) = unpinned_spec(&read, table, pinned_npm) {
        return Err(format!("{runner} {name} {value} has no exact version; {NPM_HINT}"));
    }
    let Some(positional) = read.positional else {
        return Err(format!("{runner} names nothing to run; {NPM_HINT}"));
    };
    if !read.has(table.specs) && !pinned_npm(positional) {
        return Err(format!(
            "{runner} runs {positional} without an exact version; {NPM_HINT}"
        ));
    }
    Ok(())
}

fn uvx(words: &[String]) -> Result<(), String> {
    let read = read_options(words, &UVX, "uvx")?;
    if let Some((name, value)) = unpinned_spec(&read, &UVX, pinned_python) {
        return Err(format!("uvx {name} {value} has no exact version; {UVX_HINT}"));
    }
    let Some(positional) = read.positional else {
        return Err(format!("uvx names nothing to run; {UVX_HINT}"));
    };
    if !read.has(&["--from"]) && !at_python(positional) {
        return Err(format!("uvx runs {positional} without an exact version; {UVX_HINT}"));
    }
    Ok(())
}

fn pipx(words: &[String]) -> Result<(), String> {
    let Some(rest) = words
        .split_first()
        .filter(|(first, _)| *first == "run")
        .map(|(_, rest)| rest)
    else {
        return Err(format!("pipx is accepted only as pipx run; {PIPX_HINT}"));
    };
    let read = read_options(rest, &PIPX_RUN, "pipx run")?;
    if let Some((name, value)) = unpinned_spec(&read, &PIPX_RUN, pinned_python) {
        return Err(format!("pipx run {name} {value} has no exact version; {PIPX_HINT}"));
    }
    let Some(positional) = read.positional else {
        return Err(format!("pipx run names nothing to run; {PIPX_HINT}"));
    };
    if !read.has(&["--spec"]) && !exact_python(positional) {
        return Err(format!(
            "pipx run runs {positional} without an exact version; {PIPX_HINT}"
        ));
    }
    Ok(())
}

/// The tag is what follows ":" after the last "/"; a digest is enough, and an image with "@" must have one.
fn image_problem(image: &str, runner: &str) -> Result<(), String> {
    let pinned = if image.contains('@') {
        image.rsplit_once("@sha256:").is_some_and(|(_, digest)| {
            digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
    } else {
        let last = image.rsplit_once('/').map_or(image, |(_, last)| last);
        last.split_once(':').is_some_and(|(_, tag)| {
            tag != "latest"
                && tag.len() <= 128
                && !tag.starts_with(['.', '-'])
                && all(tag, |b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        })
    };
    if pinned {
        Ok(())
    } else {
        Err(format!(
            "{runner} runs the image {image} without a fixed tag; {IMAGE_HINT}"
        ))
    }
}

/// docker run and the like: -i and --rm, the image the first word after the options.
fn container_runner(words: &[String], runner: &str) -> Result<(), String> {
    let Some(rest) = words
        .split_first()
        .filter(|(first, _)| *first == "run")
        .map(|(_, rest)| rest)
    else {
        return Err(format!("{runner} is accepted only as {runner} run -i --rm IMAGE:TAG"));
    };
    let read = read_options(rest, &CONTAINER_RUN, &format!("{runner} run"))?;
    if !read.has(&["-i", "--interactive"]) {
        return Err(format!("{runner} run needs -i, so that the server reads its messages"));
    }
    if !read.has(&["--rm"]) {
        return Err(format!("{runner} run needs --rm, so that no container is left behind"));
    }
    let Some(image) = read.positional else {
        return Err(format!("{runner} run names no image; {IMAGE_HINT}"));
    };
    image_problem(image, runner)
}

/// A module query of go: a host with a dot, a path, then "@" and the version, which this gives.
fn module_version(word: &str) -> Option<&str> {
    let (host, path) = word.split_once('/')?;
    let (name, top) = host.rsplit_once('.')?;
    let host_fits = !name.is_empty()
        && host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
        && top.len() >= 2
        && top.bytes().all(|b| b.is_ascii_alphabetic());
    let (path, version) = path.split_once('@')?;
    // `.` of a regular expression matches no line terminator.
    let fits = host_fits && !path.chars().any(js::is_space) && !version.contains(['\n', '\r', '\u{2028}', '\u{2029}']);
    fits.then_some(version)
}

fn go_version(version: &str) -> bool {
    let Some(version) = version.strip_prefix('v') else {
        return false;
    };
    match version.find(['-', '+']) {
        Some(at) => version.get(..at).is_some_and(three_numbers) && version.get(at + 1..).is_some_and(suffix),
        None => three_numbers(version),
    }
}

/// go run: every word that is a module query names an exact version.
fn go(words: &[String]) -> Result<(), String> {
    let Some((first, rest)) = words.split_first() else {
        return Ok(());
    };
    if first != "run" {
        return Ok(());
    }
    match rest
        .iter()
        .find(|word| module_version(word).is_some_and(|version| !go_version(version)))
    {
        Some(loose) => Err(format!(
            "go run runs {loose} without an exact version; write the module as path@v1.2.3"
        )),
        None => Ok(()),
    }
}

const NPX_INSTEAD: &str = "npx with an exact version";
const OTHER_INSTEAD: &str = "npx, bunx, uvx or pipx run with an exact version, or a program you installed";

/// Programs that can download and run a package in ways ksproxy cannot read: what to use instead.
fn instead(program: &str) -> Option<&'static str> {
    Some(match program {
        "npm" | "pnpm" | "pnpx" | "yarn" => NPX_INSTEAD,
        "bun" => "bunx with an exact version",
        "uv" => "uvx with an exact version, or python for a script of your own",
        "deno" => "npx with an exact version, or node for a script of your own",
        "dnx" | "pixi" | "mise" | "corepack" => OTHER_INSTEAD,
        _ => return None,
    })
}

/// `^python(?:\d+(?:\.\d+)?)?$`.
fn is_python(program: &str) -> bool {
    program.strip_prefix("python").is_some_and(|version| {
        version.is_empty() || (version.split('.').count() <= 2 && version.split('.').all(digits))
    })
}

/// The module of python -m among the options of the interpreter, when it is one that runs packages, and what to use.
fn python_module(words: &[String]) -> Option<(&str, &'static str)> {
    let mut words = words.iter().map(String::as_str);
    while let Some(word) = words.next() {
        if !word.starts_with('-') {
            return None;
        }
        if let Some(joined) = word.strip_prefix("-m") {
            let module = if joined.is_empty() { words.next()? } else { joined };
            return match module {
                "pipx" => Some((module, "pipx run with an exact version")),
                "uv" => Some((module, "uvx with an exact version")),
                _ => None,
            };
        }
        if word == "-W" || word == "-X" {
            words.next();
        }
    }
    None
}

fn refused(what: &str, instead: &str) -> String {
    format!("{what} is not accepted: it can download and run a package that ksproxy cannot see pinned; use {instead}")
}

/// None when the command may run, else why not. The program is compared by its base name in lower case, as a disk that
/// ignores case runs npx for NPX.
pub fn pin_problem(argv: &[String]) -> Option<String> {
    let (first, words) = argv.split_first()?;
    let written = js::path::basename(first, None);
    let program = js::lower(&written);
    let checked = match program.as_str() {
        "npx" => npm_runner(words, &NPX, "npx"),
        "bunx" => npm_runner(words, &BUNX, "bunx"),
        "uvx" => uvx(words),
        "pipx" => pipx(words),
        "docker" | "podman" | "nerdctl" | "finch" => container_runner(words, &program),
        "go" => go(words),
        other => {
            if let Some(instead) = instead(other) {
                return Some(refused(&written, instead));
            }
            let module = is_python(other).then(|| python_module(words)).flatten();
            return module.map(|(module, instead)| refused(&format!("{written} -m {module}"), instead));
        }
    };
    checked.err()
}

#[cfg(test)]
mod tests;
