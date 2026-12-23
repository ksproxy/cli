//! src/inventory-access.js: who can change the inventory files, checked before ksproxy opens anything, as ssh checks its
//! key files with StrictModes. A file that another user can change decides what ksproxy runs: so the inventory file and
//! every folder above it must belong to the user who runs ksproxy or to root, and neither group nor others may write
//! them. A folder that others may write but that is root's and has the sticky bit (such as /tmp) may stand above the
//! file. Both the path as given and its real path are checked, so that a link takes nothing out of the check.

use crate::inventory::Inventory;
use ksp_base::checks::known_hosts_files;
use ksp_base::text::sanitize_for_terminal;
use ksp_base::{Env, js, paths};
use serde_json::Value;
use std::cell::OnceCell;
use std::collections::HashSet;
use std::io;
use std::os::unix::fs::MetadataExt;

/// What is known of one node, as `lstat` gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stat {
    pub uid: u32,
    pub gid: u32,
    pub mode: u32,
    pub dev: u64,
    pub ino: u64,
    pub is_dir: bool,
    pub is_link: bool,
}

/// Why a call of the file system failed: the code of the error, such as `ENOENT`, when it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsError {
    pub code: Option<String>,
    pub message: String,
}

/// The file system as the check reads it, which a test can stand in for.
pub trait FileSystem {
    fn realpath(&self, path: &str) -> Result<String, FsError>;
    fn lstat(&self, path: &str) -> Result<Stat, FsError>;
    /// As `lstat`, following links.
    fn stat(&self, path: &str) -> Result<Stat, FsError>;
    fn readlink(&self, path: &str) -> Result<String, FsError>;
    fn read(&self, path: &str) -> Result<Vec<u8>, FsError>;
}

/// The file system of this machine.
pub struct Real;

fn failed(error: &io::Error, syscall: &str, path: &str) -> FsError {
    FsError {
        code: js::error_code(error).map(str::to_owned),
        message: js::system_error(error, syscall, &[path]),
    }
}

fn stat_of(found: &std::fs::Metadata) -> Stat {
    Stat {
        uid: found.uid(),
        gid: found.gid(),
        mode: found.mode(),
        dev: found.dev(),
        ino: found.ino(),
        is_dir: found.is_dir(),
        is_link: found.is_symlink(),
    }
}

fn text(path: std::path::PathBuf) -> String {
    path.into_os_string().to_string_lossy().into_owned()
}

// The most links that are followed for one path.
const MAX_LINKS: usize = 40;

impl FileSystem for Real {
    // As `fs.realpathSync` of Node, part by part: each link is put in place of its target, and the walk starts again.
    fn realpath(&self, path: &str) -> Result<String, FsError> {
        let mut whole = js::path::resolve_in("/", &[path]);
        'links: for _ in 0..=MAX_LINKS {
            let mut current = "/".to_owned();
            let mut rest = whole.get(1..).unwrap_or_default();
            while !rest.is_empty() {
                let (part, after) = rest.split_once('/').unwrap_or((rest, ""));
                let base = format!("{current}{part}");
                if self.lstat(&base)?.is_link {
                    // A link that leads nowhere, or round in a circle, fails here.
                    self.stat(&base)?;
                    let target = js::path::resolve_in(&current, &[&self.readlink(&base)?]);
                    whole = js::path::resolve_in("/", &[&target, after]);
                    continue 'links;
                }
                current = format!("{base}/");
                rest = after;
            }
            return Ok(whole);
        }
        Err(FsError {
            code: Some("ELOOP".into()),
            message: String::new(),
        })
    }

    fn lstat(&self, path: &str) -> Result<Stat, FsError> {
        let found = std::fs::symlink_metadata(path).map_err(|error| failed(&error, "lstat", path))?;
        Ok(stat_of(&found))
    }

    fn stat(&self, path: &str) -> Result<Stat, FsError> {
        let found = std::fs::metadata(path).map_err(|error| failed(&error, "stat", path))?;
        Ok(stat_of(&found))
    }

    fn readlink(&self, path: &str) -> Result<String, FsError> {
        std::fs::read_link(path)
            .map(text)
            .map_err(|error| failed(&error, "readlink", path))
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, FsError> {
        std::fs::read(path).map_err(|error| failed(&error, "open", path))
    }
}

/// Whose files are checked, and where. A user id of None checks nothing.
pub struct Checker<'a> {
    pub fs: &'a dyn FileSystem,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
}

/// One file or folder that fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub path: String,
    pub reasons: Vec<String>,
    pub fixes: Vec<String>,
}

/// What `inspect_files` found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Inspected {
    pub problems: Vec<Problem>,
    /// The user can change one of the files: the user owns it or a folder above it. Only meaningful with no problem.
    pub warn: bool,
}

/// The check of the files of some projects, or of the files that inventories name.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Access {
    /// The lines of a refusal; with one there is no warn.
    pub refusal: Option<Vec<String>>,
    pub problems: Vec<Problem>,
    pub warn: bool,
}

/// The one line of a start that the user can change the inventory of.
pub const CAN_CHANGE: &str = "you can change the inventory, so an agent that runs as you could change the rules before your next start; see Inventory permissions in the README";

impl Checker<'static> {
    /// The check of this process on this machine.
    pub fn own() -> Checker<'static> {
        // SAFETY: getuid and getgid take nothing and cannot fail.
        #[allow(unsafe_code)]
        let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
        Checker {
            fs: &Real,
            uid: Some(uid),
            gid: Some(gid),
        }
    }
}

const GROUP_WRITE: u32 = 0o020;
const OTHER_WRITE: u32 = 0o002;
const STICKY: u32 = 0o1000;

// The lines of a text file as lists of the fields between colons, or None when it cannot be read. A line that starts
// with + or - (a compat entry that pulls in another source) makes the file None: it cannot tell who is in a group.
fn colon_lines(file: &str, fs: &dyn FileSystem) -> Option<Vec<Vec<String>>> {
    let bytes = fs.read(file).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let lines = || text.split('\n');
    if lines().any(|line| line.starts_with(['+', '-'])) {
        return None;
    }
    let fields = lines().map(|line| line.split(':').map(str::to_owned).collect::<Vec<_>>());
    Some(fields.filter(|fields| fields.len() >= 4).collect())
}

// The places that /etc/nsswitch.conf reads users and groups from that ksproxy can see in /etc/passwd and /etc/group.
const LOCAL_SOURCES: [&str; 3] = ["files", "compat", "systemd"];

// Without the parts in brackets: /\[[^\]]*\]/g made a space.
fn without_brackets(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('[') {
        let Some((_, after)) = after.split_once(']') else {
            break;
        };
        out.push_str(before);
        out.push(' ');
        rest = after;
    }
    out.push_str(rest);
    out
}

// Whether /etc/nsswitch.conf takes users and groups from the local files only. A source such as ldap or sssd could give
// another user the group. A file that cannot be read, or a line that is not there, says no.
fn local_only(fs: &dyn FileSystem) -> bool {
    let Ok(bytes) = fs.read("/etc/nsswitch.conf") else {
        return false;
    };
    let text = String::from_utf8_lossy(&bytes);
    ["passwd:", "group:"].iter().all(|database| {
        let line = text.split('\n').find_map(|line| line.strip_prefix(database));
        line.is_some_and(|line| {
            let named = without_brackets(line.split('#').next().unwrap_or_default());
            let sources = js::split_space(&named).into_iter().filter(|source| !source.is_empty());
            sources.into_iter().all(|source| LOCAL_SOURCES.contains(&source))
        })
    })
}

// A field of digits as Number reads it: a float, so that a long one is no error.
fn id_of(field: Option<&String>) -> Option<f64> {
    let field = field.filter(|field| !field.is_empty() && field.bytes().all(|b| b.is_ascii_digit()))?;
    field.parse().ok()
}

/// Whether `gid` is a private group of the user `uid`, as Debian and Ubuntu give each user: /etc/group has that gid
/// once, with the name of the user and no member but the user, and /etc/passwd has the user and no other user with it
/// as the primary group; users and groups come from the local files only. On macOS the group staff lists root, so it
/// never is.
pub fn is_private_group(uid: u32, gid: Option<u32>, fs: &dyn FileSystem) -> bool {
    let users = colon_lines("/etc/passwd", fs);
    let groups = colon_lines("/etc/group", fs);
    let (Some(users), Some(groups), Some(gid)) = (users, groups, gid) else {
        return false;
    };
    if !local_only(fs) {
        return false;
    }
    let (uid, gid) = (Some(f64::from(uid)), Some(f64::from(gid)));
    let me = users.iter().find(|fields| id_of(fields.get(2)) == uid);
    let mut named = groups.iter().filter(|fields| id_of(fields.get(2)) == gid);
    let (Some(me), Some(group), None) = (me, named.next(), named.next()) else {
        return false;
    };
    let name = me.first();
    if group.first() != name {
        return false;
    }
    if users
        .iter()
        .any(|fields| id_of(fields.get(3)) == gid && id_of(fields.get(2)) != uid)
    {
        return false;
    }
    let members = group.get(3).map(|members| members.split(',')).into_iter().flatten();
    members
        .filter(|member| !member.is_empty())
        .all(|member| Some(member) == name.map(String::as_str))
}

// Every folder above a path, and the path itself, first the path.
fn prefixes(file: &str) -> Vec<String> {
    let mut out = vec![file.to_owned()];
    let mut at = js::path::dirname(file);
    while out.last() != Some(&at) {
        out.push(at.clone());
        at = js::path::dirname(&at);
    }
    out
}

// A path as a shell takes it in a command that is shown to the owner: as it is, or in single quotes.
fn shell_word(text: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b);
    if !text.is_empty() && text.bytes().all(plain) {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

// Why a node is not safe, and the commands that fix it. `strict`: the node is the inventory file itself, which has no
// sticky exemption. `group_ok` is asked only for a group-writable node.
fn reasons_of(
    st: &Stat,
    uid: u32,
    strict: bool,
    file: &str,
    group_ok: impl FnOnce() -> bool,
) -> (Vec<String>, Vec<String>) {
    let (mut reasons, mut fixes) = (Vec::new(), Vec::new());
    let word = shell_word(file);
    if st.uid != uid && st.uid != 0 {
        reasons.push(format!("owned by user {}, not by you or root", st.uid));
        // As root, chown to root's own name would hand a folder of another user to root: run ksproxy as that user.
        if uid != 0 {
            fixes.push(format!("sudo chown $(id -un) {word}"));
        }
    }
    if st.is_link {
        return (reasons, fixes);
    }
    // A sticky folder of root is a folder of the system: it is no fix to change its mode, even when it is used as the
    // file.
    let system = st.is_dir && st.uid == 0 && st.mode & STICKY != 0;
    let sticky = !strict && system;
    let group = !sticky && st.mode & GROUP_WRITE != 0 && !group_ok();
    let others = !sticky && st.mode & OTHER_WRITE != 0;
    let (who, flags) = match (group, others) {
        (true, true) => ("its group and others", "go"),
        (true, false) => ("its group", "g"),
        (false, true) => ("others", "o"),
        (false, false) => return (reasons, fixes),
    };
    reasons.push(format!("writable by {who}"));
    if !system {
        let sudo = if st.uid == uid { "" } else { "sudo " };
        fixes.push(format!("{sudo}chmod {flags}-w {word}"));
    }
    (reasons, fixes)
}

// The nearest folder above a path that is there, or the root.
fn nearest_folder(file: &str, fs: &dyn FileSystem) -> String {
    let mut dir = js::path::dirname(file);
    loop {
        if fs.lstat(&dir).is_ok() {
            return dir;
        }
        let up = js::path::dirname(&dir);
        if up == dir {
            return dir;
        }
        dir = up;
    }
}

// The problems of a check, each told once under the first name and the first reasons that were found for it.
#[derive(Default)]
struct Found {
    keys: HashSet<String>,
    problems: Vec<Problem>,
}

impl Found {
    fn refuse(&mut self, key: &str, path: &str, reasons: Vec<String>, fixes: Vec<String>) {
        if self.keys.insert(key.to_owned()) {
            self.problems.push(Problem {
                path: path.to_owned(),
                reasons,
                fixes,
            });
        }
    }

    fn cannot_check(&mut self, path: &str, error: &FsError) {
        let why = error.code.as_ref().unwrap_or(&error.message);
        self.refuse(path, path, vec![format!("cannot be checked: {why}")], Vec::new());
    }
}

// The errors of a path that is not there: the file is not an inventory yet, and loading it says so.
fn is_missing(error: &FsError) -> bool {
    matches!(error.code.as_deref(), Some("ENOENT" | "ENOTDIR"))
}

/// Checks files (`inspectFiles`); a file that is not there is left out, or with `missing`, for files that the inventory
/// names, has its nearest folder checked. There is one problem for each file or folder that fails.
pub fn inspect_files(files: &[String], checker: &Checker<'_>, missing: bool) -> Inspected {
    let mut found = Found::default();
    let mut warn = false;
    let Some(uid) = checker.uid else {
        return Inspected::default();
    };
    let fs = checker.fs;
    let mut seen = HashSet::new();
    // A node of this user whose group is a private group of this user may be group-writable.
    let private_group = OnceCell::new();
    let group_ok = |st: &Stat| {
        st.uid == uid
            && Some(st.gid) == checker.gid
            && *private_group.get_or_init(|| is_private_group(uid, checker.gid, fs))
    };
    for file in files {
        // Only a relative path needs the folder that this runs in; without it the path cannot be checked.
        let mut given = match js::path::resolve(&[file]) {
            Ok(given) => given,
            Err(error) => {
                found.cannot_check(file, &failed(&error, "uv_cwd", file));
                continue;
            }
        };
        let mut stands_in = false;
        let real = match fs.realpath(&given) {
            Ok(real) => real,
            Err(error) if !is_missing(&error) => {
                found.cannot_check(&given, &error);
                continue;
            }
            Err(_) if !missing => continue,
            Err(_) => {
                // A file that is not there yet can be made by whoever can write its folder: the nearest folder that is
                // there is held to the rule, with no sticky exemption, since a new name is not protected.
                given = nearest_folder(&given, fs);
                stands_in = true;
                match fs.realpath(&given) {
                    Ok(real) => real,
                    Err(error) => {
                        found.cannot_check(&given, &error);
                        continue;
                    }
                }
            }
        };
        // The paths to walk: the path as given, its real path, and the target of every link met on the way. Only the
        // file itself (or the folder that stands in for it, or the target of a link that is the file) is checked
        // strictly.
        let mut queue = vec![(given, true), (real, true)];
        let mut at = 0;
        while let Some((walked, strict)) = queue.get(at).cloned() {
            for (i, name) in prefixes(&walked).iter().enumerate() {
                let strict_node = i == 0 && strict;
                let st = match fs.lstat(name) {
                    Ok(st) => st,
                    Err(error) => {
                        found.cannot_check(name, &error);
                        continue;
                    }
                };
                // A node that is checked strictly is told apart from the same node met as a folder above another file.
                let key = format!("{}:{}", st.dev, st.ino);
                if !seen.insert(format!("{key}:{strict_node}")) {
                    continue;
                }
                let (mut reasons, mut fixes) = reasons_of(&st, uid, strict_node, name, || group_ok(&st));
                if !reasons.is_empty() {
                    if stands_in && strict_node && at < 2 {
                        // The folder is not the file: its mode is not ours to fix, so the advice is another file.
                        reasons.push(
                            "the inventory names a file in it that is not there yet: name a file in a folder that only you can write".into(),
                        );
                        fixes.clear();
                    }
                    found.refuse(&key, name, reasons, fixes);
                }
                warn |= st.uid == uid;
                if st.is_link {
                    match fs.readlink(name) {
                        Ok(target) => {
                            let target = js::path::resolve_in("/", &[&js::path::dirname(name), &target]);
                            queue.push((target, strict_node));
                        }
                        Err(error) => found.cannot_check(name, &error),
                    }
                }
            }
            at += 1;
        }
    }
    Inspected {
        problems: found.problems,
        warn,
    }
}

// One file or folder that fails, with its reasons and its fix.
fn describe(problem: &Problem) -> String {
    let fix = if problem.fixes.is_empty() {
        String::new()
    } else {
        format!("; fix: {}", problem.fixes.join("; "))
    };
    let text = format!("{}: {}{fix}", problem.path, problem.reasons.join("; "));
    sanitize_for_terminal(&text)
}

fn refused(what: &str) -> String {
    format!("{what} can be changed by other users, so it is not used")
}

/// The lines of a refusal: one that says what is wrong, then one for each file or folder.
pub fn refusal_lines(problems: &[Problem], what: &str) -> Vec<String> {
    let lines = problems.iter().map(|problem| format!("  {}", describe(problem)));
    std::iter::once(format!("{}:", refused(what))).chain(lines).collect()
}

/// The refusal as one line, for a line of doctor.
pub fn refusal_text(problems: &[Problem], what: &str) -> String {
    let problems: Vec<String> = problems.iter().map(describe).collect();
    format!("{}: {}", refused(what), problems.join(" | "))
}

/// The inventory files of projects, None the default inventory.
pub fn files_of(projects: &[Option<&str>], env: &Env) -> Result<Vec<String>, String> {
    let file = |project: &Option<&str>| paths::inventory_path(&paths::with_project(env, *project));
    projects.iter().map(file).collect()
}

/// The check for projects of `env` (`checkAccess`).
pub fn check_access(projects: &[Option<&str>], env: &Env, checker: &Checker<'_>) -> Result<Access, String> {
    let Inspected { problems, warn } = inspect_files(&files_of(projects, env)?, checker, false);
    let refusal = (!problems.is_empty()).then(|| refusal_lines(&problems, "the inventory"));
    let warn = warn && refusal.is_none();
    Ok(Access {
        refusal,
        problems,
        warn,
    })
}

// The folder that holds a file to write, or the nearest folder above it that is there, and its owner.
fn blocking_folder(file: &str, fs: &dyn FileSystem) -> (String, Option<u32>) {
    let mut dir = js::path::dirname(file);
    loop {
        if let Ok(found) = fs.stat(&dir) {
            return (dir, Some(found.uid));
        }
        let up = js::path::dirname(&dir);
        if up == dir {
            return (dir, None);
        }
        dir = up;
    }
}

/// What to tell the owner when a write of an inventory file failed with the code `code`: a text for a refused write,
/// None for any other error. It never advises to run ksproxy with sudo, since its home folder would be the one of root.
pub fn unwritable_text(file: &str, code: Option<&str>, fs: &dyn FileSystem) -> Option<String> {
    let code = code.filter(|code| matches!(*code, "EACCES" | "EPERM" | "EROFS"))?;
    let (dir, uid) = blocking_folder(file, fs);
    Some(if uid == Some(0) {
        format!(
            "cannot write {file}: {dir} is owned by root and you cannot write there, so it needs sudo to change (not sudo ksproxy: its home folder would be the one of root); see Inventory permissions in the README"
        )
    } else {
        format!("cannot write {file}: no permission to write in {dir} ({code})")
    })
}

/// The files that inventories name and that ksproxy trusts or hands to ssh: the extra CA files and the known hosts
/// files of the options of ssh targets, of the tunnels of kubernetes targets and of the routes. Not the key files of
/// ssh, which ssh checks itself.
pub fn named_files(inventories: &[&Inventory]) -> Vec<String> {
    let mut files = Vec::new();
    for inventory in inventories {
        let list = |key: &str| {
            let list = inventory.targets().get(key).and_then(Value::as_array);
            list.into_iter().flatten()
        };
        let known = |options: Option<&Value>| known_hosts_files(options.unwrap_or(&Value::Null));
        files.extend(list("extraCaFiles").filter_map(|entry| Some(entry.get("path")?.as_str()?.to_owned())));
        files.extend(list("ssh").flat_map(|target| known(target.get("options"))));
        files.extend(list("kubernetes").flat_map(|target| known(target.get("tunnel").and_then(|t| t.get("options")))));
        files.extend(inventory.route_known_hosts());
    }
    // /dev/null is the usual value that switches known hosts off: no one can change what it holds.
    let mut seen = HashSet::new();
    files.retain(|file| file != "/dev/null" && seen.insert(file.clone()));
    files
}

/// The check of the files that inventories name (`checkNamed`). There is no warn.
pub fn check_named(inventories: &[&Inventory], checker: &Checker<'_>) -> Access {
    let problems = inspect_files(&named_files(inventories), checker, true).problems;
    let refusal = (!problems.is_empty()).then(|| refusal_lines(&problems, "a file that the inventory names"));
    Access {
        refusal,
        problems,
        warn: false,
    }
}
