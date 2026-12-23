//! src/projects.js, what the other inventory files and the live sessions of other projects keep from a command: their
//! ports, the files that hold credentials, and the names of their credential variables.

use crate::inventory::{Inventory, UrlCheck, validate_inventory_with};
use crate::portforward::FORWARD_KINDS;
use crate::raw_inventory::{forward_items, raw_items, repeated_key_problem};
use ksp_base::checks::known_hosts_files;
use ksp_base::json_place::json_error_place;
use ksp_base::paths::{self, PROJECT_DEFAULT};
use ksp_base::projects::{live_sessions, project_folders};
use ksp_base::session::SESSION_FILE;
use ksp_base::traits::{Kind, Kinds};
use ksp_base::trust::{MAX_FILE_BYTES, ReadError, read_limited_file};
use ksp_base::{Env, Object, js, refs};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::io::ErrorKind;

/// Every inventory file but the one of this command, read as JSON and not checked.
#[derive(Default)]
pub struct Others {
    /// Where each comes from, in a message, and what it holds.
    pub others: Vec<(String, Value)>,
    /// The first file, or the projects folder, that exists and cannot be read.
    pub unreadable: Option<String>,
    pub reason: Option<String>,
}

/// The ports that other files and sessions name, each with where it is named first.
#[derive(Debug, Default)]
pub struct UsedPorts {
    pub used: Vec<(i64, String)>,
    pub unreadable: Option<String>,
    pub reason: Option<String>,
}

/// The files that local targets may never reach, and why no local target may open.
#[derive(Debug, Default)]
pub struct SecretFiles {
    pub files: Vec<String>,
    pub problem: Option<String>,
}

// The raw values may hold what a file should not, so none of them is shown.
impl std::fmt::Debug for Others {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Others")
            .field("others", &self.others.len())
            .field("unreadable", &self.unreadable)
            .field("reason", &self.reason)
            .finish()
    }
}

// Where a port comes from, in a message: a project, the default, or projects/default.json, which no command uses as a
// project.
fn where_of(project: Option<&str>) -> String {
    match project {
        None => "the default inventory".into(),
        Some(PROJECT_DEFAULT) => "projects/default.json".into(),
        Some(project) => format!("project {project}"),
    }
}

// The names of the files projects/NAME.json whose NAME passes the project rule, `default` too, in name order. A folder
// that is missing, or is a file, holds none.
fn project_files(folder: &str) -> std::io::Result<Vec<String>> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut names = Vec::new();
    for entry in entries {
        let file = entry?.file_name().to_string_lossy().into_owned();
        let name = file.strip_suffix(".json").filter(|name| paths::is_project_name(name));
        names.extend(name.map(str::to_owned));
    }
    names.sort();
    Ok(names)
}

// Why a file gives nothing: it is not there, it cannot be used (with what a refusal says of it), or it is JSON that
// Node reads and `parse` does not, such as 128 levels or a number that no f64 holds (DIFFERENCES.md).
enum Unread {
    Missing,
    Bad(Option<String>),
    Unparsed,
}

// A text that `parse` refuses and that is JSON all the same.
pub(crate) fn unparsed(text: &str, parse: fn(&str) -> Result<Value, js::NotJson>) -> bool {
    parse(text).is_err() && json_error_place(text).is_none()
}

// `parse` reads the text of the file: `js::parse`, or `js::parse_lossy` where a file that cannot be read would let a
// variable through.
fn read_other(file: &str, parse: fn(&str) -> Result<Value, js::NotJson>) -> Result<Value, Unread> {
    let bytes = read_limited_file(file, false, MAX_FILE_BYTES).map_err(|error| match &error {
        ReadError::System(system, _) if system.kind() == ErrorKind::NotFound => Unread::Missing,
        ReadError::System(..) => Unread::Bad(None),
        ReadError::File(_) => Unread::Bad(Some(error.message(file))),
    })?;
    let text = String::from_utf8_lossy(&bytes);
    if unparsed(&text, parse) {
        return Err(Unread::Unparsed);
    }
    let raw = parse(&text).map_err(|_| Unread::Bad(None))?;
    match repeated_key_problem(&text) {
        Some(problem) => Err(Unread::Bad(Some(problem))),
        None => Ok(raw),
    }
}

// The other files: the default inventory.json, then each projects/NAME.json. With `stop_at_first` the reading ends at
// the first that exists and cannot be read; else such a file is passed over.
// The second value: the files that were passed over although Node reads them.
fn read_others(env: &Env, stop_at_first: bool) -> Result<(Others, Vec<String>), String> {
    let own = paths::project_of(env)?;
    let folder = paths::projects_dir(env)?;
    let mut found = Others::default();
    let mut passed = Vec::new();
    let names = match project_files(&folder) {
        Ok(names) => names,
        Err(_) if stop_at_first => {
            found.unreadable = Some(folder);
            return Ok((found, passed));
        }
        Err(_) => Vec::new(),
    };
    let default = paths::inventory_path(&paths::with_project(env, None))?;
    for project in std::iter::once(None).chain(names.iter().map(|name| Some(name.as_str()))) {
        if project == own {
            continue;
        }
        let file = project.map_or_else(
            || default.clone(),
            |project| js::path::join(&[&folder, &format!("{project}.json")]),
        );
        // Past the first bad file only the names of variables are read: half a surrogate pair, which Node takes and
        // `js::parse` does not, may not hide a file there.
        let parse = if stop_at_first { js::parse } else { js::parse_lossy };
        match read_other(&file, parse) {
            Ok(raw) => found.others.push((where_of(project), raw)),
            Err(Unread::Missing) => {}
            Err(why) if stop_at_first => {
                found.unreadable = Some(file);
                found.reason = match why {
                    Unread::Bad(reason) => reason,
                    Unread::Missing | Unread::Unparsed => None,
                };
                break;
            }
            Err(Unread::Unparsed) => passed.push(file),
            Err(Unread::Bad(_)) => {}
        }
    }
    Ok((found, passed))
}

/// Every inventory file but the one of this command, up to the first that cannot be read (`otherInventories`).
pub fn other_inventories(env: &Env) -> Result<Others, String> {
    Ok(read_others(env, true)?.0)
}

/// Every other inventory file that can be read, the files after a bad one too (`readableInventories`).
pub fn readable_inventories(env: &Env) -> Result<Vec<(String, Value)>, String> {
    Ok(read_others(env, false)?.0.others)
}

// The end of the refusal of an address that cannot be read yet: of `check_service_url`, which reviewers and kinds use.
const WAITING: &str = "(the package for it is not built in)";

/// `every_credential` with the check of the address of a reviewer given.
pub fn every_credential_with(
    env: &Env,
    inventories: &Others,
    kinds: &Kinds,
    url: &UrlCheck,
) -> Result<Vec<String>, String> {
    let unknown = |why: String| format!("the credential variables of every inventory cannot be named: {why}");
    let beyond = |file: &str| unknown(format!("{file} holds JSON that cannot be read here"));
    let file = paths::inventory_path(env)?;
    let own = match read_other(&file, js::parse_lossy) {
        Ok(raw) => Some(raw),
        Err(Unread::Unparsed) => return Err(beyond(&file)),
        Err(Unread::Missing | Unread::Bad(_)) => None,
    };
    let all;
    let readable = if inventories.unreadable.is_none() {
        &inventories.others
    } else {
        let (others, passed) = read_others(env, false)?;
        if let Some(file) = passed.first() {
            return Err(beyond(file));
        }
        all = others.others;
        &all
    };
    let mut names = Vec::new();
    for raw in own.iter().chain(readable.iter().map(|(_, raw)| raw)) {
        match validate_inventory_with(raw, kinds, url) {
            Ok(inventory) => names.extend(inventory.credential_variables(kinds)),
            Err(error) if error.0.ends_with(WAITING) => return Err(unknown(error.0)),
            // A file that is no valid inventory names none.
            Err(_) => {}
        }
    }
    Ok(names)
}

/// The credential variables that every valid inventory file names, this project's first (`everyCredential`). A
/// credential command and a keychain program never get any of them: on an error the caller runs none, since the names
/// are then not known.
pub fn every_credential(env: &Env, inventories: &Others, kinds: &Kinds) -> Result<Vec<String>, String> {
    every_credential_with(env, inventories, kinds, &ksp_base::checks::check_service_url)
}

// The entries of one kind in a file read as JSON: the objects of its lists, wherever they stand.
fn entries_of(raw: &Value, key: &str) -> Vec<Object> {
    let items = raw_items(raw, key).into_iter();
    items.filter_map(Value::as_object).cloned().collect()
}

// Number.isInteger: a port as a file or a session writes it.
fn integer(value: &Value) -> Option<i64> {
    let number = value.as_f64().filter(|number| number.fract() == 0.0)?;
    value.as_i64().or_else(|| {
        // A number too great for i64 is no port that any target has.
        (number.abs() < 9.0e18).then(|| {
            #[allow(clippy::cast_possible_truncation)]
            let whole = number as i64;
            whole
        })
    })
}

/// The ports that the other files and the live sessions of the other projects name, by the ports of each kind that has
/// them, then the localPort of each port forward and the ports that those sessions hold for theirs (`usedPorts`).
pub fn used_ports(env: &Env, inventories: &Others, kinds: &Kinds) -> Result<UsedPorts, String> {
    let own = paths::project_of(env)?;
    let mut sessions = live_sessions(env);
    sessions.retain(|live| live.project.as_deref() != own);
    let mut used: BTreeMap<i64, usize> = BTreeMap::new();
    let mut listed: Vec<(i64, String)> = Vec::new();
    let mut name = |port: i64, place: &str| {
        used.entry(port).or_insert_with(|| {
            listed.push((port, place.to_owned()));
            listed.len()
        });
    };
    for kind in &kinds.0 {
        // None: a kind without ports.
        if kind.ports(&[]).is_none() {
            continue;
        }
        let key = kind.names().key;
        let files = inventories.others.iter();
        let files = files.map(|(place, raw)| (place.clone(), entries_of(raw, key)));
        let running = sessions.iter().map(|live| {
            let targets = live.session.get("targets").and_then(Value::as_array);
            let targets = targets.into_iter().flatten().filter_map(Value::as_object);
            let own_kind = targets.filter(|t| t.get("kind").and_then(Value::as_str) == Some(key));
            (where_of(live.project.as_deref()), own_kind.cloned().collect())
        });
        for (place, entries) in files.chain(running) {
            for port in kind.ports(&entries).unwrap_or_default() {
                name(port, &place);
            }
        }
    }
    for (place, raw) in &inventories.others {
        let entries = FORWARD_KINDS.iter().flat_map(|key| forward_items(raw, key));
        for port in entries.filter_map(|entry| integer(entry.get("localPort")?)) {
            name(port, place);
        }
    }
    for live in &sessions {
        let held = live.session.get("forwardPorts").and_then(Value::as_array);
        for port in held.into_iter().flatten().filter_map(integer) {
            name(port, &where_of(live.project.as_deref()));
        }
    }
    let unreadable = inventories.unreadable.clone();
    let unreadable = match unreadable {
        Some(file) => Some(file),
        None => unread_session(env, own)?,
    };
    Ok(UsedPorts {
        used: listed,
        unreadable,
        reason: inventories.reason.clone(),
    })
}

// The session file of another project that Node reads and ksproxy cannot: whether it runs, and what ports it holds,
// is not known.
fn unread_session(env: &Env, own: Option<&str>) -> Result<Option<String>, String> {
    let folders = project_folders(env);
    for project in std::iter::once(None).chain(folders.iter().map(|name| Some(name.as_str()))) {
        if project == own {
            continue;
        }
        let folder = paths::session_dir(&paths::with_project(env, project))?;
        let file = js::path::join(&[&folder, SESSION_FILE]);
        let text = std::fs::read(&file).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        if text.is_ok_and(|text| unparsed(&text, js::parse_lossy)) {
            return Ok(Some(file));
        }
    }
    Ok(None)
}

// The key file that the tunnel of a raw entry names, whatever it is, and the known hosts files of its options.
fn tunnel_keys(entry: &Object) -> Vec<Value> {
    let Some(tunnel) = entry.get("tunnel").and_then(Value::as_object) else {
        return Vec::new();
    };
    let identity = tunnel.get("identityFile").cloned();
    let known = known_hosts_files(tunnel.get("options").unwrap_or(&Value::Null));
    identity.into_iter().chain(known.into_iter().map(Value::from)).collect()
}

// The keys of every { "from": "file" } source anywhere in a file, valid or not. A list of what is left to read, never
// a recursion.
fn source_files(raw: &Value) -> Vec<Value> {
    let mut found = Vec::new();
    let mut left = vec![raw];
    while let Some(item) = left.pop() {
        match item {
            Value::Object(object) => {
                if object.get("from").and_then(Value::as_str) == Some("file") {
                    found.extend(object.get("key").cloned());
                }
                left.extend(object.values());
            }
            Value::Array(list) => left.extend(list),
            _ => {}
        }
    }
    found
}

/// The files that local targets may never reach in the other inventory files (`otherSecretFiles`): what each kind says
/// of its entries there, the key files of their tunnels, the extra CA files and every file source, each an absolute
/// path, normalised and kept once.
pub fn other_secret_files(inventories: &Others, kinds: &Kinds) -> Result<Vec<String>, String> {
    let raws = || inventories.others.iter().map(|(_, raw)| raw);
    let mut files: Vec<Value> = Vec::new();
    for kind in &kinds.0 {
        for raw in raws() {
            let entries = entries_of(raw, kind.names().key);
            files.extend(kind.secret_files(&entries).into_iter().map(Value::from));
        }
    }
    for kind in &kinds.0 {
        for raw in raws() {
            let entries = entries_of(raw, kind.names().key);
            files.extend(entries.iter().flat_map(tunnel_keys));
        }
    }
    files.extend(raws().flat_map(|raw| raw_items(raw, "extraCaFiles")).cloned());
    files.extend(raws().flat_map(source_files));
    let mut seen = HashSet::new();
    let mut kept = Vec::new();
    for file in files.iter().filter_map(Value::as_str) {
        let file = paths::expand_home(file)?;
        if js::path::is_absolute(&file) {
            let file = js::path::resolve_in("/", &[&file]);
            if seen.insert(file.clone()) {
                kept.push(file);
            }
        }
    }
    Ok(kept)
}

// The end of a refusal for a file that could not be read.
fn reason_of(reason: Option<&str>) -> String {
    reason.map_or_else(String::new, |reason| format!(": {reason}"))
}

/// The files that local targets may never reach: those of this command's inventory, then those of every other one
/// (`everySecretFile`).
pub fn every_secret_file(inventory: &Inventory, inventories: &Others, kinds: &Kinds) -> Result<SecretFiles, String> {
    let mut files = Vec::new();
    for kind in &kinds.0 {
        let targets = inventory.targets().get(kind.names().key).and_then(Value::as_array);
        let targets = targets.into_iter().flatten().filter_map(Value::as_object);
        files.extend(kind.secret_files(&targets.cloned().collect::<Vec<_>>()));
    }
    files.extend(inventory.route_key_files());
    let extra = inventory.targets().get("extraCaFiles").and_then(Value::as_array);
    let extra = extra
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("path")?.as_str());
    files.extend(extra.map(str::to_owned));
    files.extend(inventory.credential_files().iter().cloned());
    files.extend(other_secret_files(inventories, kinds)?);
    files.retain(|file| !refs::is_secret_ref(&Value::from(file.as_str())));
    let problem = inventories.unreadable.as_ref().map(|file| {
        let why = reason_of(inventories.reason.as_deref());
        format!("cannot read {file} to protect the files it names{why}")
    });
    Ok(SecretFiles { files, problem })
}

// The refusal of a port that another file or live session names.
fn used_text(port: i64, ports: &UsedPorts) -> Option<String> {
    let (_, place) = ports.used.iter().find(|(used, _)| *used == port)?;
    Some(format!(
        "port {port} is also used by {place}; give each project its own port"
    ))
}

// The refusal while a file cannot be read: any port of it could be the one that is asked about.
fn unreadable_text(ports: &UsedPorts) -> Option<String> {
    let file = ports.unreadable.as_ref()?;
    let why = reason_of(ports.reason.as_deref());
    Some(format!("cannot read {file} to check its ports{why}"))
}

/// Why a target may not open because of its ports (`portProblem`). Only a kind that has ports is checked.
pub fn port_problem(kind: &dyn Kind, target: &Object, ports: &UsedPorts) -> Option<String> {
    kind.ports(&[])?;
    unreadable_text(ports).or_else(|| {
        let own = kind.ports(std::slice::from_ref(target)).unwrap_or_default();
        own.into_iter().find_map(|port| used_text(port, ports))
    })
}

/// Why one port of a port forward may not open (`portTaken`); None also for no port.
pub fn port_taken(port: Option<i64>, ports: &UsedPorts) -> Option<String> {
    let port = port?;
    unreadable_text(ports).or_else(|| used_text(port, ports))
}

#[cfg(test)]
mod tests;
