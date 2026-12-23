//! src/secret-file.js: the private files of a secret that is a whole file: a kubeconfig, an ssh key or the client file
//! of Kafka. They stand in one folder of their own, private, inside a folder that the caller gives (the session folder
//! of the project), so that removing them removes nothing else. The folder is 0700 and each file 0600, both from the
//! moment they exist. No text of this module holds a value, a path, or anything that kubectl printed: the errors name
//! the secret.
//!
//! What a word of a command may not reach (`limitsChecker`) is in `ksp_base::file_limits`.

use crate::cleared::Cleared;
use ksp_base::exec::{Options, run};
use ksp_base::js::{self, error_code, path};
use ksp_base::paths::{kubectl_bin, random_hex};
use ksp_base::refs::secret_name_of;
use ksp_base::traits::{Boxed, PlaceFile, SecretFiles, Stop};
use ksp_base::{Env, Object};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

#[cfg(test)]
mod tests;

/// The folder of the private files, in the session folder.
pub const PRIVATE_FOLDER: &str = "private";
/// The time limit of the check of a kubeconfig.
pub const KUBECTL_VIEW_LIMIT: Duration = Duration::from_millis(30_000);
// kubectl prints a few times more than it reads; a kubeconfig is at most 64 KiB.
const VIEW_MAX_BYTES: usize = 2 * 1024 * 1024;
const KEYS: [&str; 4] = ["kubeconfig", "identityFile", "clientConfig", "tunnel.identityFile"];

// The file name for the key of a target: only letters, digits, ".", "-" and "_". A target name with another sign is made
// safe, with a part of its hash so that two names never share a file.
fn file_name(target: &str, key: &str) -> String {
    // /^[A-Za-z0-9][A-Za-z0-9-]{0,30}$/
    let plain = target.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if plain && (1..=31).contains(&target.len()) && !target.starts_with('-') {
        return format!("{target}.{key}");
    }
    let safe = |unit: u16| match char::from_u32(unit.into()) {
        Some(c) if c.is_ascii_alphanumeric() || c == '-' => c,
        _ => '_',
    };
    let safe: String = target.encode_utf16().take(31).map(safe).collect();
    let hash = Sha256::digest(target.as_bytes());
    let hash: String = hash.iter().take(4).map(|byte| format!("{byte:02x}")).collect();
    format!("{safe}_{hash}.{key}")
}

// The content of the file: the value with one line end at its end, and for an ssh key every CR LF, and a CR alone, as
// LF. OpenSSH refuses a key without its last line end or with CR LF.
fn content_of(key: &str, value: &str) -> Cleared {
    // Room for the line end, so that the buffer never grows.
    let mut out = Vec::with_capacity(value.len() + 1);
    let mut bytes = value.bytes().peekable();
    while let Some(byte) = bytes.next() {
        if byte == b'\r' && key.ends_with("identityFile") {
            bytes.next_if_eq(&b'\n');
            out.push(b'\n');
        } else {
            out.push(byte);
        }
    }
    while out.last() == Some(&b'\n') {
        out.pop();
        if out.last() == Some(&b'\r') {
            out.pop();
        }
    }
    out.push(b'\n');
    Cleared::new(out)
}

fn own_uid() -> u32 {
    // SAFETY: getuid only gives a number.
    unsafe { libc::getuid() }
}

fn make_folder(folder: &str, recursive: bool) -> io::Result<()> {
    DirBuilder::new().recursive(recursive).mode(0o700).create(folder)
}

// Makes the folder, or takes the one that is there when it is a folder (never a link) of this user, and closes it to
// everyone else. A umask can only take bits away, so the folder is never more open than 0700. False: it is no such
// folder, or someone else can write in the folder around it and could swap it.
fn own_folder(folder: &str) -> io::Result<bool> {
    let parent = path::dirname(folder);
    make_folder(&parent, true).map_err(|error| match fs::metadata(&parent) {
        // A link that leads nowhere: Rust says that the name is taken, Node why it cannot be followed.
        Err(follow) if error.kind() == ErrorKind::AlreadyExists => follow,
        _ => error,
    })?;
    make_folder(folder, false).or_else(|error| match error.kind() {
        ErrorKind::AlreadyExists => Ok(()),
        _ => Err(error),
    })?;
    let found = fs::symlink_metadata(folder)?;
    let around = fs::metadata(&parent)?;
    let safe = around.uid() == own_uid() && around.mode() & 0o022 == 0;
    if !found.is_dir() || found.uid() != own_uid() || !safe {
        return Ok(false);
    }
    fs::set_permissions(folder, Permissions::from_mode(0o700))?;
    Ok(true)
}

// Opens a new file, never more open than 0600; never a file or a link that is there.
fn open_new(file: &str) -> io::Result<fs::File> {
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(file)
}

// Writes a new file of mode 0600. The change of the mode only gives the owner back a bit that the umask took.
fn create_file(file: &str, content: &[u8]) -> io::Result<()> {
    let mut out = open_new(file)?;
    out.set_permissions(Permissions::from_mode(0o600))?;
    out.write_all(content)
}

// False when it stayed.
fn remove_quietly(file: &str) -> bool {
    fs::remove_file(file).map_or_else(|error| error.kind() == ErrorKind::NotFound, |()| true)
}

fn private_folder(dir: &str) -> String {
    path::join(&[dir, PRIVATE_FOLDER])
}

/// The names of the private files that stand in `dir` now, for doctor: after a crash of start they stay until the next
/// start.
pub fn left_secret_files(dir: &str) -> Vec<String> {
    let names = || {
        let folder = private_folder(dir);
        // A link or a file in the place of the folder is itself left over; a link is not followed.
        if !fs::symlink_metadata(&folder)?.is_dir() {
            return Err(ErrorKind::NotADirectory.into());
        }
        fs::read_dir(&folder)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect::<io::Result<Vec<String>>>()
    };
    match names() {
        Ok(mut names) => {
            names.sort_by(|a, b| js::compare_units(a, b));
            names
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
        Err(_) => vec![PRIVATE_FOLDER.to_owned()],
    }
}

/// Removes every private file in `dir`, at the next start and at the end of start. False when something stayed.
pub fn remove_secret_files(dir: &str) -> bool {
    let folder = private_folder(dir);
    let removed = fs::symlink_metadata(&folder).and_then(|found| {
        if found.is_dir() {
            fs::remove_dir_all(&folder)
        } else {
            fs::remove_file(&folder)
        }
    });
    let gone = |error: io::Error| matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory);
    removed.map_or_else(gone, |()| true)
}

// The objects of a list; none for anything else.
fn objects(value: Option<&Value>) -> Vec<&Object> {
    let items = value.and_then(Value::as_array).into_iter().flatten();
    items.filter_map(Value::as_object).collect()
}

// `one.name === wanted`: two fields that are missing are the same, two lists or objects never are.
fn same(one: Option<&Value>, wanted: Option<&Value>) -> bool {
    one == wanted && !one.is_some_and(|value| value.is_array() || value.is_object())
}

// What is wrong with the kubeconfig that `kubectl config view` gave, or None. The text names the place and never a
// value. `inside` is the folder of the private files: a kubectl that resolves a relative path would give a path into it.
fn kubeconfig_problem(config: &Object, inside: &str) -> Option<String> {
    let within = format!("{inside}/");
    let is_relative = |value: Option<&Value>| {
        let text = value.and_then(Value::as_str).unwrap_or_default();
        !text.is_empty() && (!path::is_absolute(text) || text.starts_with(&within))
    };
    let clusters = objects(config.get("clusters"));
    let users = objects(config.get("users"));
    for (i, one) in clusters.iter().enumerate() {
        if is_relative(
            one.get("cluster")
                .and_then(|cluster| cluster.get("certificate-authority")),
        ) {
            return Some(format!(
                "clusters[{i}].cluster.certificate-authority is a relative path; use certificate-authority-data or an absolute path"
            ));
        }
    }
    for (i, one) in users.iter().enumerate() {
        let user = one.get("user");
        for (field, instead) in [
            ("client-certificate", "client-certificate-data"),
            ("client-key", "client-key-data"),
            ("tokenFile", "token"),
        ] {
            if is_relative(user.and_then(|user| user.get(field))) {
                return Some(format!(
                    "users[{i}].user.{field} is a relative path; use {instead} or an absolute path"
                ));
            }
        }
        // The oidc provider reads this file relative to the working folder of kubectl.
        let provider = user.and_then(|user| {
            user.get("auth-provider")?
                .get("config")?
                .get("idp-certificate-authority")
        });
        if is_relative(provider) {
            return Some(format!(
                "users[{i}].user.auth-provider.config.idp-certificate-authority is a relative path; use idp-certificate-authority-data or an absolute path"
            ));
        }
        let command = user.and_then(|user| user.get("exec")?.get("command"));
        // A name without a "/" is looked up on PATH.
        if command.and_then(Value::as_str).is_some_and(|text| text.contains('/')) && is_relative(command) {
            return Some(format!(
                "users[{i}].user.exec.command is a relative path; use a program name or an absolute path"
            ));
        }
    }
    let current = config
        .get("current-context")
        .filter(|name| name.as_str().is_some_and(|name| !name.is_empty()));
    let contexts = objects(config.get("contexts"));
    let named = |list: &[&Object], name: Option<&Value>, field: &str| {
        let one = list.iter().find(|one| same(one.get("name"), name))?;
        one.get(field)?.as_object().cloned()
    };
    let missing = || {
        if current.is_none() {
            return Some("it has no current-context");
        }
        let Some(context) = named(&contexts, current, "context") else {
            return Some("its current-context names no context");
        };
        let Some(cluster) = named(&clusters, context.get("cluster"), "cluster") else {
            return Some("the cluster of its current context is missing");
        };
        // Without a server, as without a cluster, kubectl goes to 127.0.0.1:8080.
        if !cluster.get("server").is_some_and(js::is_truthy) {
            return Some("the cluster of its current context has no server");
        }
        let user = users.iter().any(|one| same(one.get("name"), context.get("user")));
        (!user).then_some("the user of its current context is missing")
    };
    missing().map(str::to_owned)
}

// The problem in what kubectl printed, for a file in the folder `inside`.
fn view_problem(printed: &[u8], inside: &str) -> Option<String> {
    match js::parse(&String::from_utf8_lossy(printed)) {
        Ok(Value::Object(config)) => kubeconfig_problem(&config, inside),
        _ => Some(UNREADABLE.to_owned()),
    }
}

const UNREADABLE: &str = "kubectl cannot read it as a kubeconfig";

/// Checks the kubeconfig in `file` with `kubectl config view`, without `--raw`. Gives None, or the text of what is wrong,
/// which starts with `name`. What kubectl prints is a secret too (the arguments and variables of an exec command, the
/// tokens of an auth provider, a password in a URL): it stays here, in memory. Its error text quotes parts of the file,
/// so it is never passed on. `env` is the environment of kubectl, without the credential variables. A kuberc of the owner
/// is switched off (KUBERC=off; KUBECTL_KUBERC alone does not do it), and the three flags are given, so that no default of
/// one adds `--raw` or leaves a user out.
pub async fn check_kubeconfig(file: &str, name: &str, env: &Env, stop: Option<Stop>) -> Option<String> {
    check_within(file, name, env, stop, KUBECTL_VIEW_LIMIT).await
}

async fn check_within(file: &str, name: &str, env: &Env, stop: Option<Stop>, limit: Duration) -> Option<String> {
    let mut own = env.clone();
    own.insert("KUBERC".to_owned(), "off".to_owned());
    own.insert("KUBECTL_KUBERC".to_owned(), "false".to_owned());
    let mut options = Options::new(&own);
    options.stop = stop.clone();
    options.timeout = limit;
    options.max_bytes = VIEW_MAX_BYTES;
    options.stop_at_limit = true;
    let args = [
        "config",
        "view",
        "-o",
        "json",
        "--raw=false",
        "--minify=false",
        "--flatten=false",
        "--kubeconfig",
        file,
    ];
    let ran = run(&kubectl_bin(env), &args, options).await;
    let (printed, _said) = (Cleared::new(ran.stdout), Cleared::new(ran.stderr));
    let problem = if is_stopped(stop.as_ref()) {
        Some("stopped before the kubeconfig was checked".to_owned())
    } else if ran.spawn_error.is_some() {
        Some("kubectl could not start, so the kubeconfig was not checked".to_owned())
    } else if ran.timed_out {
        Some("kubectl took too long, so the kubeconfig was not checked".to_owned())
    } else if ran.exit_code != Some(0) || ran.truncated {
        Some(UNREADABLE.to_owned())
    } else {
        view_problem(&printed, &path::dirname(file))
    };
    problem.map(|problem| format!("{name}: {problem}"))
}

fn is_stopped(stop: Option<&Stop>) -> bool {
    stop.is_some_and(|stop| *stop.borrow())
}

#[derive(Default)]
struct State {
    closed: bool,
    // The path of each file with the name of its secret, in the order they were made: as given, and with the links of the
    // folder resolved.
    made: Vec<(String, String)>,
    // The copy that may still become the file, by the path of the file.
    latest: HashMap<String, String>,
}

impl State {
    fn note(&mut self, file: &str, name: &str) {
        match self.made.iter_mut().find(|(made, _)| made == file) {
            Some((_, old)) => name.clone_into(old),
            None => self.made.push((file.to_owned(), name.to_owned())),
        }
    }
}

// A copy beside the final file, under a name of its own. It goes with this value: `keep` has moved it away by then.
struct Draft {
    draft: String,
    file: String,
}

impl Drop for Draft {
    fn drop(&mut self) {
        remove_quietly(&self.draft);
    }
}

/// What a private file is made of.
#[derive(Clone, Copy)]
pub struct WriteFile<'a> {
    pub target: &'a str,
    /// "kubeconfig", "identityFile", "clientConfig" or "tunnel.identityFile".
    pub key: &'a str,
    /// What a text calls the secret, such as LAB_KUBECONFIG.
    pub name: &'a str,
    pub value: Option<&'a str>,
}

/// The private files of one folder, the session folder of a project. Writing the same target and key again, at a
/// reconnect, replaces the file in one step. A check of a kubeconfig that was overtaken, by a removal, a newer write or a
/// stop, writes nothing, and one that is dropped leaves no copy.
///
/// `close` ends it. One that is dropped without it, as when start fails half way, removes its files then. After a kill
/// they stay until the next start (`remove_secret_files`).
pub struct PrivateFiles {
    dir: String,
    folder: String,
    /// The environment of kubectl.
    env: Env,
    // Held for the few calls of the file system of a write or a removal, never while kubectl runs.
    state: Mutex<State>,
}

impl PrivateFiles {
    /// `env` is the environment of kubectl, without the credential variables. It fails only where there is no working
    /// folder for a relative `dir`.
    pub fn new(dir: &str, env: Env) -> io::Result<Self> {
        Ok(PrivateFiles {
            dir: dir.to_owned(),
            folder: path::resolve(&[dir, PRIVATE_FOLDER])?,
            env,
            state: Mutex::default(),
        })
    }

    /// The folder of the files.
    pub fn folder(&self) -> &str {
        &self.folder
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn write_draft(&self, state: &mut State, one: WriteFile<'_>) -> Result<Draft, String> {
        let WriteFile {
            target,
            key,
            name,
            value,
        } = one;
        if !KEYS.contains(&key) {
            return Err(format!("no private file for the key {key}"));
        }
        let content = content_of(key, value.unwrap_or_default());
        if *content == *b"\n" {
            return Err(format!("{name} is empty"));
        }
        if state.closed {
            return Err(format!("{name}: not written, since the run is ending"));
        }
        // ssh expands these in the path of a key file.
        if key.ends_with("identityFile") && (self.folder.contains('%') || self.folder.contains("${")) {
            return Err(format!(
                "{name}: the path of the folder for private files holds % or ${{, which ssh reads as special; set KSPROXY_STATE_DIR to another folder"
            ));
        }
        let failed = |error: io::Error| cannot_write(name, &error);
        let base = file_name(target, key);
        let file = path::join(&[&self.folder, &base]);
        let draft = Draft {
            draft: format!("{file}.{}.tmp", random_hex(6).map_err(failed)?),
            file,
        };
        state.note(&draft.file, name);
        if !own_folder(&self.folder).map_err(failed)? {
            return Err(format!(
                "{name}: the folder for private files is not a folder of this user"
            ));
        }
        create_file(&draft.draft, &content).map_err(failed)?;
        let real = fs::canonicalize(&self.folder).map_err(failed)?;
        state.note(&path::join(&[&real.to_string_lossy(), &base]), name);
        state.latest.insert(draft.file.clone(), draft.draft.clone());
        Ok(draft)
    }

    /// Writes a file and gives its path.
    pub fn write(&self, one: WriteFile<'_>) -> Result<String, String> {
        let state = &mut *self.state();
        let draft = self.write_draft(state, one)?;
        keep(state, &draft, one.name, None)
    }

    /// Checks a first private copy, and only the copy that passed becomes the file: a file of before stays when the new
    /// value fails.
    pub async fn write_kubeconfig(
        &self,
        target: &str,
        name: &str,
        value: Option<&str>,
        stop: Option<Stop>,
    ) -> Result<String, String> {
        let one = WriteFile {
            target,
            key: "kubeconfig",
            name,
            value,
        };
        let draft = self.write_draft(&mut self.state(), one)?;
        match check_kubeconfig(&draft.draft, name, &self.env, stop.clone()).await {
            Some(problem) => Err(problem),
            None => keep(&self.state(), &draft, name, stop.as_ref()),
        }
    }

    /// Removes one file; false when it stayed.
    pub fn remove(&self, target: &str, key: &str) -> bool {
        let file = path::join(&[&self.folder, &file_name(target, key)]);
        let mut state = self.state();
        state.latest.remove(&file);
        remove_quietly(&file)
    }

    /// Removes every file; false when something stayed.
    pub fn remove_all(&self) -> bool {
        self.removed(&mut self.state())
    }

    fn removed(&self, state: &mut State) -> bool {
        state.latest.clear();
        remove_secret_files(&self.dir)
    }

    /// The end of the run: removes everything, and nothing is written from now on. False when something stayed.
    pub fn close(&self) -> bool {
        let mut state = self.state();
        state.closed = true;
        self.removed(&mut state)
    }
}

impl Drop for PrivateFiles {
    fn drop(&mut self) {
        // Not after `close`: a clone that a reader of lines held on to must not remove what the next run wrote here.
        let mut state = std::mem::take(&mut *self.state());
        if !state.closed && !state.made.is_empty() {
            self.removed(&mut state);
        }
    }
}

fn cannot_write(name: &str, error: &io::Error) -> String {
    // The other errors are those of a path with a byte 0.
    let code = error_code(error).unwrap_or("ERR_INVALID_ARG_VALUE");
    format!("{name}: the private file cannot be written ({code})")
}

fn keep(state: &State, draft: &Draft, name: &str, stop: Option<&Stop>) -> Result<String, String> {
    if is_stopped(stop) || state.latest.get(&draft.file) != Some(&draft.draft) {
        return Err(format!(
            "{name}: not written, since it was stopped, removed or written again meanwhile"
        ));
    }
    fs::rename(&draft.draft, &draft.file).map_err(|error| cannot_write(name, &error))?;
    Ok(draft.file.clone())
}

// How many bytes of the end of a draft's name stand at the start of the text: /^\.[0-9a-f]{12}\.tmp/
fn draft_end(text: &str) -> usize {
    let digits = text.strip_prefix('.').and_then(|rest| rest.split_once(".tmp"));
    let is_draft = digits.is_some_and(|(digits, _)| {
        digits.len() == 12 && digits.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    });
    if is_draft { 17 } else { 0 }
}

impl SecretFiles for PrivateFiles {
    /// A path is given as it is, and the value of a reference is written; a kubeconfig is checked first.
    fn place<'a>(&'a self, file: PlaceFile<'a>) -> Boxed<'a, Result<String, String>> {
        Box::pin(async move {
            let PlaceFile {
                target,
                key,
                value: reference,
                secrets,
                stop,
            } = file;
            if path::is_absolute(reference) {
                return Ok(reference.to_owned());
            }
            let name = secret_name_of(reference).unwrap_or(reference);
            let value = secrets.get(reference).map(String::as_str);
            if key == "kubeconfig" {
                self.write_kubeconfig(target, name, value, stop).await
            } else {
                self.write(WriteFile {
                    target,
                    key,
                    name,
                    value,
                })
            }
        })
    }

    fn hide(&self, text: &str) -> String {
        let state = self.state();
        let mut made: Vec<&(String, String)> = state.made.iter().collect();
        // The longest first: one spelling of the folder may be the end of the other (/var and /private/var on macOS).
        made.sort_by_key(|(file, _)| std::cmp::Reverse(js::len(file)));
        made.iter().fold(text.to_owned(), |text, (file, name)| {
            let mut out = String::with_capacity(text.len());
            let mut rest = text.as_str();
            while let Some((before, after)) = rest.split_once(file.as_str()) {
                out.push_str(before);
                out.push_str(&format!("[secret {name}]"));
                rest = after.get(draft_end(after)..).unwrap_or_default();
            }
            out + rest
        })
    }

    fn remove_target(&self, target: &str) -> bool {
        // Each of them, also after one that stayed.
        KEYS.map(|key| self.remove(target, key)).iter().all(|removed| *removed)
    }

    fn paths(&self) -> Vec<String> {
        self.state().made.iter().map(|(file, _)| file.clone()).collect()
    }
}
