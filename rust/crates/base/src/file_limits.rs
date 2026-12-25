//! `limitsChecker` and `offLimits` of src/secret-file.js: what a word of a command reaches that no word may, unless a
//! rule writes it. The kinds that start a program on this machine share it.

use crate::connection_string::try_decoded;
use crate::js::{self, path, system_error};
use crate::{Env, local_folder, paths};
use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;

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

// The positions are resolved paths, so their starts tell what holds what, without reading a long path again.
fn under(file: &str, dir: &str) -> bool {
    file.strip_prefix(dir)
        .is_some_and(|rest| rest.is_empty() || dir == "/" || rest.starts_with('/'))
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

// What the system says about one name: which file it is, and for a link where that leads.
struct Found {
    id: (u64, u64),
    // None: no link. Some(None): a link that cannot be read.
    link: Option<Option<String>>,
}

type Look = Box<dyn Fn(&str) -> Option<Found> + Send + Sync>;

fn look_at(path: &str) -> Option<Found> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    let link = meta.is_symlink().then(|| {
        std::fs::read_link(path)
            .ok()
            .map(|to| to.to_string_lossy().into_owned())
    });
    Some(Found {
        id: (meta.dev(), meta.ino()),
        link,
    })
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
    // On darwin a folder is known by its identity, not by its letters: a volume may take more than one name for it. The
    // state folder, the system folders and all that is above them, each under the name that the comparisons use. Empty
    // on other systems, where one folder can stand at two places and ".." must leave it by the one that was typed.
    known: HashMap<(u64, u64), String>,
    look: Look,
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
        LimitsChecker::on_platform(paths::PLATFORM, Box::new(look_at), from, env, relative, parents)
    }

    fn on_platform(
        platform: &'static str,
        look: Look,
        from: &str,
        env: &Env,
        relative: bool,
        parents: bool,
    ) -> Result<LimitsChecker, String> {
        let resolve = |p: &str| path::resolve(&[p]).map_err(|error| system_error(&error, "uv_cwd", &[]));
        let root = paths::root_state_dir(env)?;
        let written = resolve(&root)?;
        // A Mac also has the files of its users' folders behind the data volume. Each second path stands right after its
        // first: of two names of one folder, the one that comes first in this list is the one that is known.
        let names = local_folder::realish(&root, platform).into_iter().chain([written]);
        let state: Vec<String> = names
            .flat_map(|dir| {
                let behind = (platform == "darwin").then(|| format!("{}{dir}", paths::DATA_VOLUME));
                std::iter::once(dir).chain(behind)
            })
            .collect();
        let mut known = HashMap::new();
        let named = state.iter().map(String::as_str).chain(SYSTEM_ROOTS);
        for path in named.filter(|_| platform == "darwin") {
            let mut folder = path.to_owned();
            while folder != "/" {
                if let Some(found) = look(&folder) {
                    known.entry(found.id).or_insert_with(|| folder.clone());
                }
                folder = path::dirname(&folder);
            }
        }
        let written = resolve(from)?;
        let mut checker = LimitsChecker {
            state,
            known,
            look,
            gone: HashSet::new(),
            written,
            real: String::new(),
            relative,
            parents,
            platform,
            left: MAX_STEPS,
        };
        checker.real = checker.known_path(&real_or(checker.written.clone(), platform));
        Ok(checker)
    }

    // The name under which a folder is compared: the known one, else the one without /System/Volumes/Data when that is
    // the same folder, so that ".." leaves it as the system does, else the name as it is.
    fn known_name(&self, path: String, found: &Found) -> String {
        if let Some(known) = self.known.get(&found.id) {
            return known.clone();
        }
        let plain = paths::drop_data_volume(&path, self.platform);
        if plain != path && (self.look)(&plain).is_some_and(|other| other.id == found.id) {
            return plain;
        }
        path
    }

    // The same for each folder along a path without "..", no link followed by hand.
    fn known_path(&self, path: &str) -> String {
        // A folder behind a start that macOS takes off is kept so: what is read from there goes through that start.
        if self.known.is_empty() || self.in_system(path) {
            return path.to_owned();
        }
        path.split('/')
            .filter(|name| !name.is_empty())
            .fold("/".to_owned(), |at, name| {
                let next = join(&at, name);
                match (self.look)(&next) {
                    Some(found) => self.known_name(next, &found),
                    None => next,
                }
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

    fn in_system(&self, file: &str) -> bool {
        let darwin: &[&str] = if self.platform == "darwin" {
            &paths::MAC_STARTS
        } else {
            &[]
        };
        SYSTEM_ROOTS.iter().chain(darwin).any(|root| under(file, root))
    }

    fn in_state(&self, file: &str) -> bool {
        self.state.iter().any(|dir| under(file, dir))
    }

    fn holds(&self, file: &str) -> bool {
        self.parents && self.state.iter().any(|dir| under(dir, file))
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
            let mut next = if part == ".." {
                path::dirname(&current)
            } else {
                join(&current, &part)
            };
            let mut link = None;
            if part != ".." && self.gone.contains(&current) {
                self.gone.insert(next.clone());
            } else {
                match (self.look)(&next) {
                    Some(seen) => {
                        // A link that cannot be read is taken as a name that is not there.
                        if matches!(seen.link, Some(None)) {
                            self.gone.insert(next.clone());
                        } else {
                            next = self.known_name(next, &seen);
                            link = seen.link.flatten();
                        }
                    }
                    // Not there: the name as written.
                    None => {
                        self.gone.insert(next.clone());
                    }
                }
            }
            if self.in_system(&next) {
                return (next, Some(Reach::System));
            }
            if self.in_state(&next) && !self.in_state(&current) {
                found = Some(Reach::State);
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
                        at: self.known_path(&real_or(up.clone(), self.platform)),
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
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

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
        let dir = std::env::temp_dir().join(format!("ksp-limits-{}-{name}", tmp_names::tag()));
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

    // As many ".." as lead from `dir` to "/": the folder for temporary files of a Mac is deep.
    fn up_from(dir: &str) -> String {
        "../".repeat(dir.matches('/').count())
    }

    fn reach(from: &str, env: &Env, relative: bool, word: &str) -> Option<Reach> {
        LimitsChecker::new(from, env, relative, false).unwrap().check(word)
    }

    #[test]
    fn off_limits_answers_as_node() {
        // Under the real /tmp: on a Mac it is a link, and a recorded path behind /System/Volumes/Data would there name
        // another folder than the one without it.
        // The recording ran in folders that are gone: a link loop there is a missing folder here, and both are taken as
        // written.
        answers::check_in_real_tmp("secret-file", "offLimits", |a| {
            let options = a[1].as_object().ok_or("no options")?;
            let env: Env = options["env"]
                .as_object()
                .ok_or("no env")?
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect();
            let from = options["from"].as_str().ok_or("no folder")?;
            let word = a[0].as_str().ok_or("not text")?;
            let platform = match options.get("platform").and_then(Value::as_str) {
                Some("darwin") => "darwin",
                Some(_) => "linux",
                None => paths::PLATFORM,
            };
            let relative = options.get("relative").is_some_and(|r| r == true);
            let parents = options.get("parents").is_some_and(|p| p == true);
            let checker = LimitsChecker::on_platform(platform, Box::new(look_at), from, &env, relative, parents);
            let got = checker.map_err(Thrown::from)?.check(word);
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
        let above = format!("{}proc/meminfo", up_from(&proj));
        for word in ["/proc/meminfo", "k=/sys/kernel", "a:/dev/fd/0", above.as_str()] {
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

    fn fold(name: &str) -> String {
        js::lower(name)
            .replace('\u{17f}', "s")
            .replace('\u{df}', "ss")
            .replace("e\u{301}", "\u{e9}")
            .replace("a\u{300}", "\u{e0}")
    }

    // Stands in for the volume of a Mac: finds a name in other letters, with an accent in one or two parts, and a file
    // behind /System/Volumes/Data too where the disk holds it there. The rest behind that path stands in `above`.
    fn as_a_mac_finds(above: &str, path: &str) -> Option<Found> {
        let path = path
            .strip_prefix("/.nofollow")
            .filter(|rest| rest.starts_with('/'))
            .unwrap_or(path);
        let mut names: Vec<&str> = path.split('/').filter(|name| !name.is_empty()).collect();
        let volume = ["system", "volumes", "data"];
        let shared = names.iter().zip(volume).take_while(|(a, b)| fold(a) == *b).count();
        if shared > 0 && shared == names.len() {
            return look_at(&format!(
                "{above}/{}",
                ["System", "Volumes", "Data"][..shared].join("/")
            ));
        }
        let mut found = "/".to_owned();
        if shared == volume.len() {
            let temporary = std::fs::canonicalize(std::env::temp_dir()).ok()?;
            let temporary = temporary.iter().nth(1)?.to_str()?.to_owned();
            let rest: Vec<String> = names[shared..].iter().map(|name| fold(name)).collect();
            let both = [temporary.as_str(), "users", "private"].contains(&rest[0].as_str())
                || rest.starts_with(&["usr".to_owned(), "local".to_owned()]);
            if both {
                names.drain(..shared);
            } else {
                found = above.to_owned();
            }
        }
        for name in names {
            let entry = std::fs::read_dir(&found)
                .ok()?
                .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                .find(|entry| fold(entry) == fold(name))?;
            found = join(&found, &entry);
        }
        look_at(&found)
    }

    // How a Mac finds names: the volume itself there, its stand-in elsewhere.
    fn mac_look(w: &World) -> Look {
        let above = format!("{}/above", w.base);
        for folder in ["usr", "home", "etc"] {
            std::fs::create_dir_all(format!("{above}/System/Volumes/Data/{folder}")).unwrap();
        }
        if cfg!(target_os = "macos") {
            Box::new(look_at)
        } else {
            Box::new(move |path: &str| as_a_mac_finds(&above, path))
        }
    }

    // The checker on a Mac.
    fn on_a_mac(w: &World, from: &str, env: &Env, relative: bool, parents: bool) -> LimitsChecker {
        LimitsChecker::on_platform("darwin", mac_look(w), from, env, relative, parents).unwrap()
    }

    // The stored name, and two others of it: an accent in two parts, the Kelvin sign, the long s, "ss" for the sharp s.
    const STORED: &str = "St-\u{e9}-k-s\u{df}";
    const OTHERS: [&str; 2] = ["st-\u{c9}-K-S\u{df}", "ST-E\u{301}-\u{212a}-\u{17f}ss"];

    #[test]
    fn a_folder_is_the_same_under_every_name_that_the_volume_takes() {
        let w = world("case", STORED);
        let proj = format!("{}/proj", w.base);
        symlink("/usr", format!("{proj}/out")).unwrap();
        for (i, name) in OTHERS.into_iter().enumerate() {
            let key = w.key.replace(STORED, name);
            symlink(format!("{}/{name}/session", w.base), format!("{proj}/link{i}")).unwrap();
            let words = [
                key.clone(),
                format!("../{name}/session"),
                // ".." taken as text behind a link.
                format!("out/../../{name}/session"),
                format!("file:{key}"),
                format!("{proj}/link{i}/private/web1.identityFile"),
                format!("link{i}/private/../private/web1.identityFile"),
            ];
            for word in &words {
                let found = on_a_mac(&w, &proj, &w.env, false, false).check(word);
                let relative = word.starts_with("link");
                let found = found.or_else(|| {
                    relative
                        .then(|| on_a_mac(&w, &proj, &w.env, true, false).check(word))
                        .flatten()
                });
                assert_eq!(found, Some(Reach::State), "{word}");
                if !cfg!(target_os = "macos") {
                    assert_eq!(reach(&proj, &w.env, false, word), None, "{word}");
                }
            }
            // The folder to read from, written in this way.
            let from = format!("{}/{name}/session/private", w.base);
            let found = on_a_mac(&w, &from, &w.env, true, false).check("web1.identityFile");
            assert_eq!(found, Some(Reach::State), "{from}");
        }
        // A folder that holds the state folder.
        let found = on_a_mac(&w, &proj, &w.env, false, true).check(&js::upper(&w.base));
        assert_eq!(found, Some(Reach::State));
        // Another name that only begins alike is another folder.
        let word = format!("{}/st-\u{e9}-k-ssss/x", w.base);
        assert_eq!(on_a_mac(&w, &proj, &w.env, false, false).check(&word), None);
        assert_eq!(
            on_a_mac(&w, &proj, &w.env, false, false).check("/DEV/fd/0"),
            Some(Reach::System)
        );
        if !cfg!(target_os = "macos") {
            for word in ["/PROC/meminfo", "/Sys/kernel"] {
                let found = on_a_mac(&w, &proj, &w.env, false, false).check(word);
                assert_eq!(found, Some(Reach::System), "{word}");
                assert_eq!(reach(&proj, &w.env, false, word), None, "{word}");
            }
        }
    }

    // A Mac also names a file under /System/Volumes/Data.
    #[test]
    fn the_data_volume_of_a_mac_names_the_same_folder() {
        let w = world("volume", "st");
        let proj = format!("{}/proj", w.base);
        let on = |env: &Env, parents: bool, word: &str| on_a_mac(&w, &proj, env, false, parents).check(word);
        let under = format!("/System/Volumes/Data{}", w.key);
        symlink(
            format!("/system/volumes/DATA{}/ST/session", w.base),
            format!("{proj}/link"),
        )
        .unwrap();
        for word in [
            under.clone(),
            under.replace("/System/Volumes/Data", "/system/volumes/DATA"),
            format!("k={under}"),
            format!("file:{under}"),
            format!("{proj}/link/private/web1.identityFile"),
        ] {
            assert_eq!(on(&w.env, false, &word), Some(Reach::State), "{word}");
        }
        // The folders that hold the state folder: its own, the data volume and what is above that.
        for word in [
            format!("/System/Volumes/Data{}", w.base),
            "/System/Volumes/Data".to_owned(),
            "/".to_owned(),
            "/System".to_owned(),
            "/SYSTEM/volumes".to_owned(),
            "k=/System".to_owned(),
        ] {
            assert_eq!(on(&w.env, true, &word), Some(Reach::State), "{word}");
            assert_eq!(on(&w.env, false, &word), None, "{word}");
        }
        assert_eq!(on(&w.env, true, "/System/Library"), None);
        // The state folder written in this way.
        let mut env = w.env.clone();
        env.insert("KSPROXY_STATE_DIR".into(), format!("/System/Volumes/Data{}/st", w.base));
        assert_eq!(on(&env, false, &w.key), Some(Reach::State));
        // Another volume, and another folder of this one.
        for word in [
            format!("/System/Volumes/Other{}", w.key),
            format!("/System/Volumes/Data{}/other", w.base),
        ] {
            assert_eq!(on(&w.env, false, &word), None, "{word}");
        }
    }

    // The look of `w`, but for one name.
    fn but_for(w: &World, name: String, answer: impl Fn(&Look) -> Option<Found> + Send + Sync + 'static) -> Look {
        let look = mac_look(w);
        Box::new(move |path: &str| if path == name { answer(&look) } else { look(path) })
    }

    #[test]
    fn identities_count_on_a_mac_alone() {
        let w = world("twin", "st");
        let proj = format!("{}/proj", w.base);
        let twin = format!("{proj}/twin");
        for (platform, expected) in [("darwin", Some(Reach::State)), ("linux", None)] {
            let state = format!("{}/st", w.base);
            let look = but_for(&w, twin.clone(), move |look| look(&state));
            let mut checker = LimitsChecker::on_platform(platform, look, &proj, &w.env, false, false).unwrap();
            assert_eq!(checker.check(&format!("{twin}/x")), expected, "{platform}");
        }
    }

    #[test]
    fn an_identity_is_the_device_and_the_inode() {
        let w = world("device", "st");
        let proj = format!("{}/proj", w.base);
        let twin = format!("{proj}/twin");
        let state = format!("{}/st", w.base);
        let look = but_for(&w, twin.clone(), move |look| {
            let mut found = look(&state)?;
            found.id.0 += 1;
            Some(found)
        });
        let mut checker = LimitsChecker::on_platform("darwin", look, &proj, &w.env, false, false).unwrap();
        assert_eq!(checker.check(&format!("{twin}/x")), None);
    }

    #[test]
    fn nothing_is_looked_up_below_a_link_that_cannot_be_read() {
        let w = world("shut", "st");
        let proj = format!("{}/proj", w.base);
        let shut = format!("{proj}/shut");
        let inner = format!("{shut}/inner");
        let state = format!("{}/st", w.base);
        let below = but_for(&w, inner.clone(), move |look| look(&state));
        let look: Look = Box::new(move |path: &str| {
            if path == shut {
                Some(Found {
                    id: (0, 0),
                    link: Some(None),
                })
            } else {
                below(path)
            }
        });
        let mut checker = LimitsChecker::on_platform("darwin", look, &proj, &w.env, false, false).unwrap();
        assert_eq!(checker.check(&format!("{inner}/x")), None);
    }

    #[test]
    fn a_state_folder_that_cannot_be_resolved_is_known_as_written() {
        let w = world("loop", "st");
        let proj = format!("{}/proj", w.base);
        let looped = format!("{}/loop", w.base);
        symlink(&looped, &looped).unwrap();
        let mut env = w.env.clone();
        env.insert("KSPROXY_STATE_DIR".into(), looped.clone());
        assert_eq!(reach(&proj, &env, false, &format!("{looped}/x")), Some(Reach::State));
        for name in ["loop", "LOOP"] {
            let word = format!("{}/{name}/x", w.base);
            let found = on_a_mac(&w, &proj, &env, false, false).check(&word);
            assert_eq!(found, Some(Reach::State), "{word}");
        }
    }

    // The names taken off the start of a path count as they are written: nothing else is known as one of them by what
    // the system says it is.
    #[test]
    fn a_name_taken_off_a_path_is_not_looked_up_by_identity() {
        let w = world("start-names", "st");
        let proj = format!("{}/proj", w.base);
        let thing = format!("{}/thing", w.base);
        std::fs::create_dir(&thing).unwrap();
        let other = thing.clone();
        let vol = but_for(&w, "/.vol".to_owned(), move |look| look(&thing));
        let twin = format!("{proj}/twin");
        let named = twin.clone();
        let look: Look = Box::new(move |path: &str| if path == named { vol(&other) } else { vol(path) });
        let mut checker = LimitsChecker::on_platform("darwin", look, &proj, &w.env, false, false).unwrap();
        assert_eq!(checker.check(&format!("{twin}/x")), None);
        assert_eq!(checker.check("/.vol/1/2"), Some(Reach::System));
    }

    // The folder to read from stands inside the state folder, written in other letters; ".." leaves it, and a link
    // there is taken as text too.
    #[test]
    fn above_a_folder_to_read_from_in_other_letters() {
        let w = world("above", "st");
        symlink("/usr", format!("{}/st/session/out", w.base)).unwrap();
        for name in ["st", "ST"] {
            let from = format!("{}/{name}/session/private", w.base);
            let found = on_a_mac(&w, &from, &w.env, true, false).check("../out/../x");
            assert_eq!(found, Some(Reach::State), "{from}");
        }
    }

    #[test]
    fn a_folder_of_the_system_and_the_disk_goes_on_under_its_first_name() {
        let w = world("first", "st");
        let proj = format!("{}/proj", w.base);
        let on = |word: &str| on_a_mac(&w, &proj, &w.env, false, false).check(word);
        // /usr/local is one folder under both names: ".." leaves it by the first, up to "/".
        let word = "/System/Volumes/Data/usr/local/../../proc/meminfo";
        assert_eq!(on(word), Some(Reach::System));
        // /home is another folder behind the data volume: ".." leads back there.
        assert_eq!(on("/System/Volumes/Data/home/../proc/meminfo"), None);
    }

    #[test]
    fn names_taken_off_the_start_of_a_path_count_as_the_system() {
        let w = world("off", "st");
        let proj = format!("{}/proj", w.base);
        symlink("/.vol/1/2", format!("{proj}/v")).unwrap();
        let link = format!("{proj}/v");
        let above = format!("{}.nofollow/etc", up_from(&proj));
        for word in [
            "/.nofollow/etc/hostname",
            "/.resolve/1/etc/hostname",
            "/.vol/16777220/2",
            "k=/.vol",
            "file:///.nofollow/etc/hostname",
            &above,
            &link,
        ] {
            let found = on_a_mac(&w, &proj, &w.env, false, false).check(word);
            assert_eq!(found, Some(Reach::System), "{word}");
            if !cfg!(target_os = "macos") {
                assert_eq!(reach(&proj, &w.env, false, word), None, "{word}");
            }
        }
        assert_eq!(on_a_mac(&w, &proj, &w.env, false, false).check("/.volumes/x"), None);
    }

    // test/private-files-protect.test.js, "a Mac ...": the cases that need no more of a volume than the stand-in has.
    #[test]
    fn the_cases_of_a_mac_of_the_javascript() {
        let w = world("node", "St\u{e0}te");
        let proj = format!("{}/proj", w.base);
        std::fs::write(format!("{proj}/plain.txt"), "a\n").unwrap();
        std::fs::create_dir(format!("{}/St\u{e0}te2", w.base)).unwrap();
        symlink(w.key.replace("St\u{e0}te", "ST\u{c0}TE"), format!("{proj}/link")).unwrap();
        let state = format!("{}/St\u{e0}te", w.base);
        let on = |from: &str, env: &Env, parents: bool, word: &str| on_a_mac(&w, from, env, false, parents).check(word);
        let reach = |word: &str| on(&proj, &w.env, false, word);
        for word in [
            w.key.clone(),
            w.key.replace("St\u{e0}te", "st\u{e0}te"),
            w.key.replace("St\u{e0}te", "Sta\u{300}te"),
            format!("/System/Volumes/Data{}", w.key),
            format!("{proj}/link"),
            format!("{proj}/../ST\u{c0}TE/session"),
            "../sta\u{300}te/session/private".to_owned(),
        ] {
            for given in [word.clone(), format!("--file={word}"), format!("k:{word}")] {
                assert_eq!(reach(&given), Some(Reach::State), "{given}");
            }
        }
        let from = format!("{state}/work/call");
        for word in [
            "../../SESSION/private",
            "../../../ST\u{c0}TE/session/private",
            "../..",
            "../../../st\u{e0}te",
        ] {
            assert_eq!(on(&from, &w.env, false, word), Some(Reach::State), "{word}");
        }
        for word in [
            format!("{}/ST\u{c0}TE2/x", w.base),
            format!("{proj}/PLAIN.txt"),
            "../PROJ/plain.txt".to_owned(),
            "/System/Library".to_owned(),
            js::upper(&w.base),
            "/System/Volumes/Data/not-there/x".to_owned(),
            "/System/Volumes/Data/etc/../dev/fd/3".to_owned(),
            "/.nofollower/x".to_owned(),
        ] {
            assert_eq!(reach(&word), None, "{word}");
        }
        // The state folder as the owner may write it.
        for dir in [
            js::upper(&state),
            format!("/System/Volumes/Data{state}"),
            format!("/system/volumes/DATA{state}"),
        ] {
            let mut env = w.env.clone();
            env.insert("KSPROXY_STATE_DIR".into(), dir.clone());
            for word in [w.key.clone(), format!("/System/Volumes/Data{}", w.key)] {
                assert_eq!(on(&proj, &env, false, &word), Some(Reach::State), "{dir} {word}");
            }
        }
        // Behind the starts that the system takes off a path, and by a number.
        for word in [
            format!("/.nofollow{}", w.key),
            format!("/.resolve/1{}", w.key),
            format!("/.vol/16777220/2{}", w.key),
            "/.nofollow/dev/fd/3".to_owned(),
        ] {
            for given in [word.clone(), format!("file://{word}"), format!("/dev/..{word}")] {
                assert_eq!(reach(&given), Some(Reach::System), "{given}");
            }
        }
        // A folder of the second path leaves to the parent of the first.
        // A Mac links only some folders of the two paths, /usr/local among them, which is not above the state folder.
        // It is two folders deep, so two ".." leave it.
        let other = "/System/Volumes/Data/usr/local";
        for (word, want) in [
            (format!("{other}/../../dev/fd/3"), Some(Reach::System)),
            (format!("{other}/../..{}", w.key), Some(Reach::State)),
            (
                format!("{other}/../../System/Volumes/Data{}", w.key),
                Some(Reach::State),
            ),
            (format!("{other}/not-there-ksp"), None),
        ] {
            assert_eq!(reach(&word), want, "{word}");
        }
        // With the state folder written in other letters. The stand-in gives no real path of such a name, which a Mac
        // does, so this holds on a Mac alone.
        if cfg!(target_os = "macos") {
            let mut lower = w.env.clone();
            lower.insert("KSPROXY_STATE_DIR".into(), format!("/system/volumes/data{state}"));
            let word = format!("{other}/../../dev/fd/3");
            assert_eq!(on(&proj, &lower, false, &word), Some(Reach::System));
        }
        // The folders above the state folder, and those of the system, under every name.
        let data = format!("/System/Volumes/Data{}", w.base);
        for word in [
            "/",
            &w.base,
            &js::upper(&w.base),
            "..",
            "/System",
            "/system",
            "/System/Volumes",
            "/SYSTEM/volumes",
            "/System/Volumes/Data",
            &data,
        ] {
            assert_eq!(on(&proj, &w.env, true, word), Some(Reach::State), "{word}");
            assert_eq!(on(&proj, &w.env, false, word), None, "{word}");
        }
        for word in [js::upper(&proj), "/System/Library".to_owned()] {
            assert_eq!(on(&proj, &w.env, true, &word), None, "{word}");
        }
        for word in ["/dev/fd/3", "/DEV/fd/3", "x=/Dev/fd"] {
            assert_eq!(on(&proj, &w.env, true, word), Some(Reach::System), "{word}");
        }
    }

    // A folder to read from that stands behind such a start keeps it: every word read from there goes through it.
    #[test]
    fn a_folder_to_read_from_behind_a_start_of_a_path_keeps_it() {
        let w = world("behind", "st");
        std::fs::write(format!("{}/proj/plain", w.base), "a\n").unwrap();
        let from = format!("/.nofollow{}/proj", w.base);
        let found = on_a_mac(&w, &from, &w.env, true, false).check("plain");
        assert_eq!(found, Some(Reach::System));
    }

    // The state folder is written through a link: the name that its identity is known by is the real one, not the
    // written one.
    #[test]
    fn the_real_path_of_the_state_folder_is_its_known_name() {
        let w = world("first-name", "real/st");
        symlink(format!("{}/real", w.base), format!("{}/link", w.base)).unwrap();
        let mut env = w.env.clone();
        env.insert("KSPROXY_STATE_DIR".into(), format!("{}/link/st", w.base));
        let proj = format!("{}/proj", w.base);
        let checker = LimitsChecker::on_platform("darwin", Box::new(look_at), &proj, &env, false, false).unwrap();
        let real = format!("{}/real/st", w.base);
        let id = look_at(&real).unwrap().id;
        assert_eq!(checker.known.get(&id), Some(&real));
    }

    // Of two names of one folder the one that the JavaScript sees first is kept: the second path of the real state folder
    // comes before the name as it is written.
    #[test]
    fn the_second_path_of_the_real_state_folder_names_a_folder_before_the_written_name() {
        let w = world("second-name", "real/st");
        let link = format!("{}/link", w.base);
        symlink(format!("{}/real", w.base), &link).unwrap();
        let mut env = w.env.clone();
        env.insert("KSPROXY_STATE_DIR".into(), format!("{link}/st"));
        let proj = format!("{}/proj", w.base);
        let id = look_at(&link).unwrap().id;
        // The stand-in: the data volume is the folder that the written name has as "link".
        let look: Look = Box::new(move |path: &str| look_at(if path == paths::DATA_VOLUME { &link } else { path }));
        let checker = LimitsChecker::on_platform("darwin", look, &proj, &env, false, false).unwrap();
        assert_eq!(checker.known.get(&id).map(String::as_str), Some(paths::DATA_VOLUME));
    }

    // A link that cannot be read ends the look in the JavaScript before the name is compared: it keeps the name as
    // written, also when what it is has a known name.
    #[test]
    fn a_link_that_cannot_be_read_keeps_its_name_as_written() {
        let w = world("unread-name", "st");
        let proj = format!("{}/proj", w.base);
        let state = w.env["KSPROXY_STATE_DIR"].clone();
        let named = format!("{proj}/odd");
        let id = look_at(&state).unwrap().id;
        let look: Look = Box::new(move |path: &str| {
            if path == named {
                Some(Found { id, link: Some(None) })
            } else {
                look_at(path)
            }
        });
        let mut checker = LimitsChecker::on_platform("darwin", look, &proj, &w.env, false, false).unwrap();
        assert_eq!(checker.check(&format!("{proj}/odd")), None);
    }

    // Nothing is there yet to be known by what it is, so the second path is told by its letters.
    #[test]
    fn a_state_folder_that_is_not_there_yet_is_found_behind_the_data_volume_too() {
        let w = world("later", "st");
        let mut env = w.env.clone();
        env.insert("KSPROXY_STATE_DIR".into(), format!("{}/later", w.base));
        let proj = format!("{}/proj", w.base);
        let mut checker = LimitsChecker::on_platform("darwin", Box::new(look_at), &proj, &env, false, false).unwrap();
        let word = format!("/System/Volumes/Data{}/later/x", w.base);
        assert_eq!(checker.check(&word), Some(Reach::State));
    }

    // A word that ends at a folder of the system in other letters: it is one only under the name that it is known by.
    #[test]
    fn a_folder_of_the_system_is_one_after_it_is_known_by_its_name() {
        let w = world("mapped", "st");
        let proj = format!("{}/proj", w.base);
        // A Mac has neither /proc nor /sys, and its /dev knows the case of a name.
        if cfg!(target_os = "macos") {
            return;
        }
        for word in ["/PROC", "/Sys", "/dev/FD"] {
            let found = on_a_mac(&w, &proj, &w.env, false, false).check(word);
            assert_eq!(found, Some(Reach::System), "{word}");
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

    #[test]
    fn the_look_at_a_name_gives_its_device_and_inode() {
        let meta = std::fs::symlink_metadata("/").unwrap();
        assert_eq!(look_at("/").unwrap().id, (meta.dev(), meta.ino()));
    }

    #[test]
    fn a_link_to_a_link_is_followed() {
        let w = world("chain", "st");
        let proj = format!("{}/proj", w.base);
        symlink(format!("{}/st/session", w.base), format!("{proj}/second")).unwrap();
        symlink(format!("{proj}/second"), format!("{proj}/first")).unwrap();
        let word = format!("{proj}/first/private/web1.identityFile");
        assert_eq!(reach(&proj, &w.env, false, &word), Some(Reach::State));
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
