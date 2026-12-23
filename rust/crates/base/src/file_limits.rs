//! `limitsChecker` and `offLimits` of src/secret-file.js: what a word of a command reaches that no word may, unless a
//! rule writes it. The kinds that start a program on this machine share it.

use crate::connection_string::try_decoded;
use crate::js::{self, path, system_error};
use crate::{Env, local_folder, paths};
use std::collections::HashSet;

/// What a word reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// A path through /proc, /dev/fd or /sys.
    System,
    /// A path into the root state folder of ksproxy, where the private files of keys stand while they are open.
    State,
    /// Too many names were walked for the words of one command, so that the word could not be checked.
    Many,
}

impl Reach {
    /// The word of the JavaScript.
    pub fn as_str(self) -> &'static str {
        match self {
            Reach::System => "system",
            Reach::State => "state",
            Reach::Many => "many",
        }
    }
}

// Folders whose files are those of one process or of the machine, not of this user's folders: a path through them
// names another file in each program that opens it.
const SYSTEM_ROOTS: [&str; 3] = ["/proc", "/dev/fd", "/sys"];
// The most links followed in one path.
const MAX_HOPS: usize = 40;
// The most names that are walked for the words of one command.
const MAX_STEPS: usize = 30_000;
const SEPARATORS: [char; 4] = ['=', '@', ':', ','];

// The positions are resolved paths, so their starts tell what holds what. Only as many names of `file` as `dir` has are
// compared: a long path is not read again for each of its names, and another case of a letter can have another length.
// With `insensitive`, a Mac takes the other case of a name for the same file.
fn under(file: &str, dir: &str, insensitive: bool) -> bool {
    let names = dir.trim_end_matches('/').matches('/').count();
    let end = file.match_indices('/').nth(names).map_or(file.len(), |(at, _)| at);
    let start = file.get(..end.max(1)).unwrap_or(file);
    local_folder::is_inside(start, dir, insensitive)
}

// A Mac also names a file under /System/Volumes/Data, in any case of letters: the name without it, as
// `paths::drop_data_volume` gives it for the usual case.
fn without_data_volume<'a>(file: &'a str, platform: &str) -> &'a str {
    if platform != "darwin" || !under(file, "/System/Volumes/Data", true) {
        return file;
    }
    let rest = file.match_indices('/').nth(3).and_then(|(at, _)| file.get(at..));
    rest.unwrap_or("/")
}

fn join(dir: &str, name: &str) -> String {
    if dir == "/" {
        format!("/{name}")
    } else {
        format!("{dir}/{name}")
    }
}

fn real_or(p: String, platform: &str) -> String {
    local_folder::realish(&p, platform).unwrap_or(p)
}

// A part of over 255 units is no name of a file. A unit is at most 3 bytes, so a longer part is not counted: a word of
// very many separators would take minutes.
fn too_long_for_a_name(part: &str) -> bool {
    part.len() > 255 && (part.len() > 3 * 255 || js::len(part) > 255)
}

// A position of the walk that takes ".." as text: the folder as written, and where the links led.
struct AsText {
    text: String,
    at: String,
    found: Option<Reach>,
}

/// The checker of the words of one command.
pub struct LimitsChecker {
    state: Vec<String>,
    // The positions that are not there: nothing below one is, so it needs no look.
    gone: HashSet<String>,
    written: String,
    real: String,
    relative: bool,
    parents: bool,
    platform: &'static str,
    left: usize,
}

impl LimitsChecker {
    /// `from`: the folder that the program runs in. `relative`: every path counts, not only an absolute one or one with
    /// "..". `parents`: a folder that holds the state folder counts too, since a program may read a whole folder.
    pub fn new(from: &str, env: &Env, relative: bool, parents: bool) -> Result<LimitsChecker, String> {
        LimitsChecker::on_platform(paths::PLATFORM, from, env, relative, parents)
    }

    fn on_platform(
        platform: &'static str,
        from: &str,
        env: &Env,
        relative: bool,
        parents: bool,
    ) -> Result<LimitsChecker, String> {
        let resolve = |p: &str| path::resolve(&[p]).map_err(|error| system_error(&error, "uv_cwd", &[]));
        let root = paths::root_state_dir(env)?;
        let mut state = vec![resolve(&root)?];
        state.extend(local_folder::realish(&root, platform));
        for dir in &mut state {
            *dir = without_data_volume(dir, platform).to_owned();
        }
        let written = resolve(from)?;
        Ok(LimitsChecker {
            state,
            gone: HashSet::new(),
            real: real_or(written.clone(), platform),
            written,
            relative,
            parents,
            platform,
            left: MAX_STEPS,
        })
    }

    /// What the word reaches, or None.
    pub fn check(&mut self, word: &str) -> Option<Reach> {
        let after = word.match_indices(SEPARATORS).map(|(at, sign)| at + sign.len());
        for start in std::iter::once(0).chain(after) {
            let found = word.get(start..).and_then(|text| self.scan(text, true));
            if found.is_some() {
                return found;
            }
        }
        url_paths(word).iter().find_map(|file| self.scan(file, false))
    }

    // Names of the platform differ only by case.
    fn insensitive(&self) -> bool {
        paths::is_case_insensitive(self.platform)
    }

    fn in_system(&self, file: &str) -> bool {
        let file = without_data_volume(file, self.platform);
        SYSTEM_ROOTS.iter().any(|root| under(file, root, self.insensitive()))
    }

    fn in_state(&self, file: &str) -> bool {
        let file = without_data_volume(file, self.platform);
        self.state.iter().any(|dir| under(file, dir, self.insensitive()))
    }

    fn holds(&self, file: &str) -> bool {
        let mut file = without_data_volume(file, self.platform);
        // The data volume of a Mac lies under /System/Volumes: what holds it holds all that "/" holds there.
        if self.platform == "darwin" && under("/System/Volumes/Data", file, true) {
            file = "/";
        }
        self.parents && self.state.iter().any(|dir| under(dir, file, self.insensitive()))
    }

    // One name from the folder `at`, the links it leads through followed: where it ends and what it met.
    fn step(&mut self, at: &str, name: &str) -> (String, Option<Reach>) {
        let mut pending = vec![name.to_owned()];
        let mut current = at.to_owned();
        let mut found = None;
        let mut hops = 0;
        while let Some(part) = pending.pop() {
            if part.is_empty() || part == "." {
                continue;
            }
            if self.left == 0 {
                return (current, Some(Reach::Many));
            }
            self.left -= 1;
            let next = if part == ".." {
                path::dirname(&current)
            } else {
                join(&current, &part)
            };
            if self.in_system(&next) {
                return (next, Some(Reach::System));
            }
            if self.in_state(&next) && !self.in_state(&current) {
                found = Some(Reach::State);
            }
            let mut link = None;
            if part != ".." && self.gone.contains(&current) {
                self.gone.insert(next.clone());
            } else {
                match std::fs::symlink_metadata(&next) {
                    Ok(meta) if meta.is_symlink() => {
                        link = std::fs::read_link(&next)
                            .ok()
                            .map(|to| to.to_string_lossy().into_owned());
                        if link.is_none() {
                            self.gone.insert(next.clone());
                        }
                    }
                    Ok(_) => {}
                    // Not there: the name as written.
                    Err(_) => {
                        self.gone.insert(next.clone());
                    }
                }
            }
            match link {
                Some(link) if hops < MAX_HOPS => {
                    hops += 1;
                    if path::is_absolute(&link) {
                        current = "/".to_owned();
                    }
                    pending.extend(link.split('/').rev().map(str::to_owned));
                }
                _ => current = next,
            }
        }
        (current, found)
    }

    // The paths of `text` from its start: each ends at its end or, with `cut`, at a separator.
    fn scan(&mut self, text: &str, cut: bool) -> Option<Reach> {
        let absolute = text.starts_with('/');
        let mut counts = self.relative || absolute;
        // A program may also take ".." as text: then the folders as written are walked beside those that links lead to.
        let both = text.contains("..");
        if !counts && !both {
            return None;
        }
        let mut walked = if absolute { "/".to_owned() } else { self.real.clone() };
        let mut as_text = vec![AsText {
            text: if absolute { "/".to_owned() } else { self.written.clone() },
            at: walked.clone(),
            found: None,
        }];
        for name in text.split('/') {
            let mut ends: Vec<Option<usize>> = Vec::new();
            if cut {
                ends.extend(name.match_indices(SEPARATORS).map(|(at, _)| Some(at)));
            }
            let last = ends.len();
            // None: the whole name, after which the path goes on.
            let whole_name_ends_here = std::ptr::eq(
                name.as_ptr().wrapping_add(name.len()),
                text.as_ptr().wrapping_add(text.len()),
            );
            if whole_name_ends_here {
                ends.insert(last, Some(name.len()));
            } else {
                ends.push(None);
            }
            for end in ends {
                let part = end.and_then(|end| name.get(..end)).unwrap_or(name);
                counts |= part == "..";
                let starts_the_text = std::ptr::eq(name.as_ptr(), text.as_ptr()) && part.is_empty();
                if (starts_the_text && end.is_some()) || (end.is_some() && too_long_for_a_name(part)) {
                    continue;
                }
                let (next, met) = self.step(&walked, part);
                let other = both.then(|| self.step_as_text(&as_text, part));
                if counts {
                    let other_met = other.as_ref().and_then(|other| other.found);
                    if met == Some(Reach::Many) || other_met == Some(Reach::Many) {
                        return Some(Reach::Many);
                    }
                    if met.is_some() {
                        return met;
                    }
                    let top = as_text.last().map_or("/", |top| top.text.as_str());
                    if let Some(other) = &other {
                        if other.found == Some(Reach::System) || self.in_system(&other.text) {
                            return Some(Reach::System);
                        }
                        if other.found == Some(Reach::State) || (self.in_state(&other.text) && !self.in_state(top)) {
                            return Some(Reach::State);
                        }
                    }
                    let places = [
                        Some(&next),
                        other.as_ref().map(|o| &o.text),
                        other.as_ref().map(|o| &o.at),
                    ];
                    if end.is_some() && places.iter().flatten().any(|p| self.in_state(p) || self.holds(p)) {
                        return Some(Reach::State);
                    }
                }
                if end.is_none() {
                    walked = next;
                    if let Some(other) = other {
                        if part == ".." {
                            if as_text.len() > 1 {
                                as_text.pop();
                            } else {
                                as_text = vec![other];
                            }
                        } else if !part.is_empty() && part != "." {
                            as_text.push(other);
                        }
                    }
                }
            }
        }
        None
    }

    fn step_as_text(&mut self, as_text: &[AsText], part: &str) -> AsText {
        let top = as_text
            .last()
            .map_or(("/", "/"), |top| (top.text.as_str(), top.at.as_str()));
        if part == ".." {
            let before = as_text.len().checked_sub(2).and_then(|at| as_text.get(at));
            return match before {
                Some(before) => AsText {
                    text: before.text.clone(),
                    at: before.at.clone(),
                    found: before.found,
                },
                None => {
                    let up = path::dirname(top.0);
                    AsText {
                        at: real_or(up.clone(), self.platform),
                        text: up,
                        found: None,
                    }
                }
            };
        }
        let (at, found) = self.step(top.1, part);
        let text = if part.is_empty() || part == "." {
            top.0.to_owned()
        } else {
            join(top.0, part)
        };
        AsText { text, at, found }
    }
}

// The path that a URL parser makes of a "file:" URL, not yet decoded.
fn url_path(url: &str) -> String {
    // The query and the fragment end the URL before the host is looked for.
    let after = url.get("file:".len()..).unwrap_or_default();
    let after = after.split(['?', '#']).next().unwrap_or_default();
    let path = match after.strip_prefix("//") {
        // A drive letter of Windows is no host, on every system.
        Some(rest) if !is_drive(rest.split('/').next().unwrap_or_default()) => {
            rest.find('/').map_or("", |at| rest.split_at(at).1)
        }
        Some(rest) => rest,
        None => after,
    };
    // "." and ".." are taken out as text, also written with %2e, between "/" alone: a part with %2F is one part.
    let mut parts = path.strip_prefix('/').unwrap_or(path).split('/').peekable();
    let mut kept: Vec<&str> = Vec::new();
    while let Some(part) = parts.next() {
        match part.replace("%2e", ".").replace("%2E", ".").as_str() {
            "." => {}
            ".." => {
                // ".." does not take away a drive letter at the start.
                if !matches!(kept.as_slice(), [only] if is_drive(only)) {
                    kept.pop();
                }
            }
            _ => {
                kept.push(part);
                continue;
            }
        }
        // As the last part, they leave the "/" of a folder at the end.
        if parts.peek().is_none() {
            kept.push("");
        }
    }
    let path = kept.join("/");
    match path.split_at_checked(2) {
        // "c|" at the start is written "c:".
        Some((drive, rest)) if is_drive(drive) && (rest.is_empty() || rest.starts_with('/')) => {
            format!("/{}:{rest}", drive.split_at(1).0)
        }
        _ => format!("/{path}"),
    }
}

fn is_drive(part: &str) -> bool {
    matches!(part.as_bytes(), [letter, b':' | b'|'] if letter.is_ascii_alphabetic())
}

// The path of each "file:" URL that starts somewhere in `word`, without its host, decoded: as written, since a parser
// reads ".." as text, and as a URL parser would give it (rust/DIFFERENCES.md).
fn url_paths(word: &str) -> Vec<String> {
    let decoded = |text: &str| try_decoded(text).unwrap_or_else(|| text.to_owned());
    let without_host = |url: &str| {
        let after = url.get("file:".len()..).unwrap_or_default();
        let path = match after.strip_prefix("//") {
            Some(rest) => rest.find('/').map_or("", |at| rest.get(at..).unwrap_or_default()),
            None => after,
        };
        path.split(['?', '#']).next().unwrap_or_default().to_owned()
    };
    let starts = word.char_indices().map(|(at, _)| at);
    let urls = starts.filter_map(|at| {
        let url = word.get(at..)?;
        url.get(..5)?.eq_ignore_ascii_case("file:").then_some(url)
    });
    urls.flat_map(|url| {
        // A parser drops tabs and newlines, and control characters and spaces at the end, and takes "\" as "/".
        let cleaned: String = url
            .trim_end_matches(|c| c <= ' ')
            .chars()
            .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
            .map(|c| if c == '\\' { '/' } else { c })
            .collect();
        [decoded(&url_path(&cleaned)), decoded(&without_host(url))]
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers::{self, Thrown};
    use serde_json::Value;
    use std::os::unix::fs::symlink;

    // The words of one test world: a state folder with a private key, and a project folder.
    struct World {
        base: String,
        env: Env,
        key: String,
    }

    fn world(name: &str, state: &str) -> World {
        let dir = std::env::temp_dir().join(format!("ksp-limits-{}-{name}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(dir.join("proj")).unwrap();
        let base = std::fs::canonicalize(&dir).unwrap().to_str().unwrap().to_owned();
        let folder = format!("{base}/{state}/session/private");
        std::fs::create_dir_all(&folder).unwrap();
        let key = format!("{folder}/web1.identityFile");
        std::fs::write(&key, "made-up\n").unwrap();
        let env = [("KSPROXY_STATE_DIR".to_owned(), format!("{base}/{state}"))]
            .into_iter()
            .collect();
        World { base, env, key }
    }

    fn reach(from: &str, env: &Env, relative: bool, word: &str) -> Option<Reach> {
        LimitsChecker::new(from, env, relative, false).unwrap().check(word)
    }

    #[test]
    fn off_limits_answers_as_node() {
        // The recording ran in folders that are gone: a link loop there is a missing folder here, and both are taken as
        // written.
        answers::check("secret-file", "offLimits", |a| {
            let options = a[1].as_object().ok_or("no options")?;
            let env: Env = options["env"]
                .as_object()
                .ok_or("no env")?
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect();
            let from = options["from"].as_str().ok_or("no folder")?;
            let word = a[0].as_str().ok_or("not text")?;
            let got = reach(from, &env, options.get("relative").is_some_and(|r| r == true), word);
            Ok::<_, Thrown>(got.map_or(Value::Null, |found| found.as_str().into()))
        });
    }

    // test/private-files-protect.test.js
    #[test]
    fn a_word_that_reaches_the_state_folder_or_the_system_is_found() {
        let w = world("state", "st");
        let proj = format!("{}/proj", w.base);
        assert_eq!(reach(&proj, &w.env, false, &w.key), Some(Reach::State));
        assert_eq!(
            reach(&proj, &w.env, false, &format!("file://[bad]{}", w.key)),
            Some(Reach::State)
        );
        assert_eq!(reach(&proj, &w.env, false, "file://[bad]/etc/hostname"), None);
        assert_eq!(reach(&proj, &w.env, false, "/etc/hostname"), None);
        let encoded = w.key.replace("/st/", "/s%74/");
        assert_eq!(
            reach(&proj, &w.env, false, &format!("FILE://{encoded}?x#y")),
            Some(Reach::State)
        );
        assert_eq!(
            reach(&proj, &w.env, false, &format!("file:{}", w.key.replace('/', "\\"))),
            Some(Reach::State)
        );
        for word in [
            "/proc/meminfo",
            "k=/sys/kernel",
            "a:/dev/fd/0",
            "../../../../../../../../proc/meminfo",
        ] {
            assert_eq!(reach(&proj, &w.env, false, word), Some(Reach::System), "{word}");
        }
        // A relative word counts with `relative`, or when it holds "..".
        assert_eq!(reach(&w.base, &w.env, false, "st/session"), None);
        assert_eq!(reach(&w.base, &w.env, true, "st/session"), Some(Reach::State));
        assert_eq!(reach(&proj, &w.env, false, "../st/session"), Some(Reach::State));
        // A folder that holds the state folder, with `parents`.
        let mut whole = LimitsChecker::new(&proj, &w.env, false, true).unwrap();
        assert_eq!(whole.check(&w.base), Some(Reach::State));
        assert_eq!(reach(&proj, &w.env, false, &w.base), None);
        // Through links, also with the separators of a word in their names.
        for sign in ['@', ':', ',', '='] {
            let link = format!("{proj}/s{sign}l");
            symlink(format!("{}/st/session/private", w.base), &link).unwrap();
            let word = format!("{link}/web1.identityFile");
            for word in [
                word.clone(),
                format!("k={word}"),
                format!("@{word}"),
                format!("/etc/hostname,{word}"),
                format!("{word}:/etc/hostname"),
            ] {
                assert_eq!(reach(&proj, &w.env, false, &word), Some(Reach::State), "{word}");
            }
        }
        // A trailing slash on the state folder, and a folder to read from that cannot be resolved.
        let mut slash = w.env.clone();
        slash.insert("KSPROXY_STATE_DIR".into(), format!("{}/st/", w.base));
        assert_eq!(reach(&proj, &slash, false, &w.key), Some(Reach::State));
        let looped = format!("{}/loop", w.base);
        symlink(&looped, &looped).unwrap();
        assert_eq!(reach(&looped, &w.env, false, "/etc/hostname"), None);
        assert_eq!(reach(&looped, &w.env, false, &w.key), Some(Reach::State));
    }

    // A Mac takes the other case of a name for the same file. The folders are there as written only, so that no look at
    // the disk helps.
    #[test]
    fn where_names_differ_only_by_case_another_case_is_the_same_folder() {
        let w = world("case", "St-\u{c9}-k");
        let proj = format!("{}/proj", w.base);
        let on = |platform: &'static str, parents: bool, word: &str| {
            LimitsChecker::on_platform(platform, &proj, &w.env, false, parents)
                .unwrap()
                .check(word)
        };
        // The accented letter in its other case, and the Kelvin sign, which is 3 bytes and whose small letter is 1.
        for name in ["st-\u{e9}-K", "ST-\u{c9}-\u{212a}"] {
            let key = w.key.replace("St-\u{c9}-k", name);
            for word in [key.clone(), format!("../{name}/session"), format!("file:{key}")] {
                assert_eq!(on("darwin", false, &word), Some(Reach::State), "{word}");
                assert_eq!(on("linux", false, &word), None, "{word}");
            }
        }
        // A folder that holds the state folder.
        assert_eq!(on("darwin", true, &js::upper(&w.base)), Some(Reach::State));
        assert_eq!(on("linux", true, &js::upper(&w.base)), None);
        // Another name that only begins alike is another folder.
        assert_eq!(on("darwin", false, &format!("{}/st-\u{e9}-kk/x", w.base)), None);
        for word in ["/PROC/meminfo", "/Sys/kernel", "/dev/FD/0"] {
            assert_eq!(on("darwin", false, word), Some(Reach::System), "{word}");
            assert_eq!(on("linux", false, word), None, "{word}");
        }
    }

    // A Mac also names a file under /System/Volumes/Data.
    #[test]
    fn the_data_volume_of_a_mac_names_the_same_folder() {
        let w = world("volume", "st");
        let proj = format!("{}/proj", w.base);
        let on = |platform: &'static str, env: &Env, parents: bool, word: &str| {
            LimitsChecker::on_platform(platform, &proj, env, false, parents)
                .unwrap()
                .check(word)
        };
        let under = format!("/System/Volumes/Data{}", w.key);
        symlink(
            format!("/System/Volumes/Data{}/st/session", w.base),
            format!("{proj}/link"),
        )
        .unwrap();
        let words = [
            under.clone(),
            under.replace("/System/Volumes/Data", "/system/volumes/DATA"),
            format!("k={under}"),
            format!("file:{under}"),
            format!("{proj}/link/private/web1.identityFile"),
            "link/private/../private/web1.identityFile".to_owned(),
        ];
        for word in &words {
            assert_eq!(on("darwin", &w.env, false, word), Some(Reach::State), "{word}");
            assert_eq!(on("linux", &w.env, false, word), None, "{word}");
        }
        // A folder that holds the state folder, and the data volume itself.
        for word in [
            format!("/System/Volumes/Data{}", w.base),
            "/System/Volumes/Data".to_owned(),
        ] {
            assert_eq!(on("darwin", &w.env, true, &word), Some(Reach::State), "{word}");
            assert_eq!(on("linux", &w.env, true, &word), None, "{word}");
        }
        // The folders above the data volume hold all of it, as "/" does.
        for word in ["/", "/System", "/system/volumes", "/System/Volumes", "k=/System"] {
            assert_eq!(on("darwin", &w.env, true, word), Some(Reach::State), "{word}");
            assert_eq!(on("darwin", &w.env, false, word), None, "{word}");
        }
        for word in ["/System", "/System/Volumes"] {
            assert_eq!(on("linux", &w.env, true, word), None, "{word}");
        }
        assert_eq!(on("darwin", &w.env, true, "/System/Library"), None);
        // The state folder written in this way.
        let mut env = w.env.clone();
        env.insert("KSPROXY_STATE_DIR".into(), format!("/System/Volumes/Data{}/st", w.base));
        assert_eq!(on("darwin", &env, false, &w.key), Some(Reach::State));
        assert_eq!(
            on("darwin", &w.env, false, "/System/Volumes/Data/dev/fd/0"),
            Some(Reach::System)
        );
        // Another volume, and another folder of this one.
        for word in [
            format!("/System/Volumes/Other{}", w.key),
            format!("/System/Volumes/Data{}/other", w.base),
        ] {
            assert_eq!(on("darwin", &w.env, false, &word), None, "{word}");
        }
    }

    #[test]
    fn a_state_folder_with_a_separator_in_its_path() {
        for sign in ['@', ':', ',', '='] {
            let w = world(&format!("sep{}", sign as u32), &format!("u{sign}example.com"));
            let proj = format!("{}/proj", w.base);
            for word in [w.key.clone(), format!("k={}", w.key), format!("a:{}", w.key)] {
                assert_eq!(reach(&proj, &w.env, false, &word), Some(Reach::State), "{word}");
            }
        }
    }

    // What a URL parser makes of a `file:` word, as Node answers for it.
    #[test]
    fn a_file_url_is_read_as_the_parser_of_node_reads_it() {
        let w = world("url", "st");
        let proj = format!("{}/proj", w.base);
        let key = w.key.trim_start_matches('/');
        let state = Some(Reach::State);
        for word in [
            format!("file:{key}"),
            format!("--data=@file:{key}"),
            format!("file:x/%2e%2E/{key}"),
            format!("file:/x%2Fy/../{key}"),
            format!("file:/x/%2e%2e/{key}?%zz"),
            format!("file:/x%/%2e%2e/{key}"),
            format!("file:?/../x#y/{key}/.."),
        ] {
            let expected = if word.starts_with("file:?") { None } else { state };
            assert_eq!(reach(&proj, &w.env, false, &word), expected, "{word}");
        }
        assert_eq!(
            reach(&proj, &w.env, false, "--data=@file:proc/1/environ"),
            Some(Reach::System)
        );
        // Without a path the URL names "/", which holds the state folder.
        for word in ["file://", "file://#/x", "file:", "file:x/.."] {
            let mut whole = LimitsChecker::new(&proj, &w.env, false, true).unwrap();
            assert_eq!(whole.check(word), state, "{word}");
        }
        assert_eq!(url_path("file://h/a/./b/.."), "/a/");
        assert_eq!(url_path("file://c:/a/../.."), "/c:/");
        assert_eq!(url_path("file:c|/x"), "/c:/x");
        assert_eq!(url_path("file:a/../.."), "/");
        assert_eq!(url_path("file:/a%2F/b/%2E/c%zz%2e"), "/a%2F/b/c%zz%2e");
    }

    // Every separator of a word starts a read of its own, so the time grows with the square of the length at most, as
    // in Node; a number of seconds would depend on the machine.
    #[test]
    fn a_word_of_very_many_parts_is_answered_in_time() {
        let w = world("many", "st");
        let proj = format!("{}/proj", w.base);
        let timed = |parts: usize| {
            let start = std::time::Instant::now();
            let word = format!("{}{}", "a:".repeat(parts), w.key);
            assert_eq!(reach(&proj, &w.env, false, &word), Some(Reach::State));
            assert_eq!(reach(&proj, &w.env, true, &"/a:".repeat(parts)), Some(Reach::Many));
            start.elapsed()
        };
        let (small, large) = (timed(1000), timed(4000));
        // 4 times the length: up to 16 times the time, and room for a busy machine.
        assert!(
            large < small * 24 + std::time::Duration::from_secs(1),
            "{small:?} {large:?}"
        );
        assert!(large < std::time::Duration::from_secs(60), "{large:?}");
    }

    // ".." taken as text: a folder that only the written path reaches.
    #[test]
    fn dots_are_also_read_as_text() {
        let w = world("text", "st");
        let proj = format!("{}/proj", w.base);
        assert_eq!(reach(&proj, &w.env, false, "x/.//a/b/../c/../.."), None);
        let deep = format!("{}/d/1/2/3/4/5/6/7/8/9", w.base);
        std::fs::create_dir_all(&deep).unwrap();
        let link = format!("{proj}/l");
        symlink(&deep, &link).unwrap();
        // The links lead to d/.../8, the written path to proj: only the latter has st beside it.
        assert_eq!(reach(&proj, &w.env, false, "l/../../st/session"), Some(Reach::State));
        let up = "/..".repeat(proj.matches('/').count() + 1);
        assert_eq!(
            reach(&proj, &w.env, false, &format!("{link}{up}/proc/meminfo")),
            Some(Reach::System)
        );
        assert_eq!(Reach::System.as_str(), "system");
    }
}
