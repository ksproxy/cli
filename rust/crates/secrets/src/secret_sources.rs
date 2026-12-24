//! src/secret-sources.js: where the values of the secrets of one project come from. `checkSource` is in
//! `ksp_base::credentials`, `notSetName` in `ksp_base::refs`.

use crate::cleared::{Cleared, clear_value};
use crate::secret_command::{SECRET_MAX_BYTES, SecretRun, UNUSABLE_VALUE, ValueOf, run_secret_command, value_of};
use ksp_base::Env;
use ksp_base::credentials::{Reference, Source};
use ksp_base::js::error_code;
use ksp_base::password_login::{Found, NotFound};
use ksp_base::refs::secret_name_of;
use ksp_base::time::{iso_string, now_ms};
use ksp_base::traits::{Hook, OwnerTerminal, Stop, Store, StoreRead, Typed};
use ksp_base::trust::{ReadError, read_limited_file};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use tokio::sync::OnceCell;

#[cfg(test)]
mod tests;

// Variables that make bash run a file first, or trace its commands with their values: a bash source never gets them.
const BASH_SETTINGS: [&str; 5] = ["BASH_ENV", "ENV", "SHELLOPTS", "BASHOPTS", "BASH_XTRACEFD"];

/// What the sources of one project are made of. It has no `Debug`.
pub struct Sources {
    /// The variables read at start.
    pub held: Env,
    /// The program and its arguments of each name of the inventory's `secrets`.
    pub commands: BTreeMap<String, Vec<String>>,
    /// The environment of a command: that of start without the credential variables.
    pub command_env: Env,
    /// `VaultAccess`, or what a reconnect puts around it.
    pub vault: Arc<dyn Store>,
    pub terminal: Arc<dyn OwnerTerminal>,
    /// A name that nothing gives is asked for, when the terminal can ask.
    pub ask: bool,
    /// What a question starts with: the project, when there are several.
    pub label: String,
    pub stop: Option<Stop>,
    /// Is told what `remember` did; None for a caller that never calls it.
    pub say: Option<Hook>,
    /// False at a reconnect: a command runs without the terminal and outside its lock.
    pub commands_on_terminal: bool,
    /// The references of the inventory (`CredentialRefs::refs`).
    pub refs: Vec<(String, Reference)>,
}

impl Sources {
    /// No variable, no command and no reference; nothing is asked, and a command has the terminal.
    pub fn new(vault: Arc<dyn Store>, terminal: Arc<dyn OwnerTerminal>, command_env: Env) -> Self {
        Sources {
            held: Env::new(),
            commands: BTreeMap::new(),
            command_env,
            vault,
            terminal,
            ask: false,
            label: String::new(),
            stop: None,
            say: None,
            commands_on_terminal: true,
            refs: Vec::new(),
        }
    }
}

/// Where a name that was looked up has its value from, without the value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub name: String,
    /// `env`, `command`, `store` or `typed`.
    pub source: &'static str,
    /// When the store's item was written.
    pub since: Option<String>,
}

// A value and where it is from: env, command, store, typed, file, bash or plain.
type Got = Result<(Cleared, &'static str), NotFound>;

// What the store or the question gave.
enum Kept {
    Value(Cleared, &'static str),
    Failed(String),
    /// Neither has a value; `unasked` when nothing could ask.
    Missing {
        unasked: bool,
    },
}

// A name of the store, for old fields and source objects alike.
struct Item {
    name: String,
    whole: bool,
    result: OnceCell<Kept>,
    since: Mutex<Option<String>>,
    // `remember` took it.
    taken: AtomicBool,
}

// What a result of the cache is for.
#[derive(PartialEq, Eq)]
enum Id {
    /// An old field, by its variable.
    Name(String),
    Source(Source),
    /// A secret of a whole file: it is read in another way, without a question.
    Whole(String),
}

struct Entry {
    id: Id,
    // The one that `origins` lists; None for a source that has none.
    name: Option<String>,
    result: OnceCell<Got>,
    item: OnceLock<Arc<Item>>,
    remembered: AtomicBool,
}

/// The values of the secrets of one project, one object for each start of it. A name or a source is looked up once, and
/// its result is kept until `clear`, also when it is an error or an empty answer. A lookup that is dropped keeps nothing:
/// the next one of that name begins anew.
///
/// The sources of an old field (`passwordEnv` and the like), which names a variable, in their order: the variable read at
/// start, the command that the inventory's `secrets` name for it, the value remembered in the store, and one hidden
/// question. A source object has one source and no order: `secret` is the store, then the same question; `env` the
/// variable read at start; `file` the content of the file; `bash` the output of `bash -c ARGS`. The store and the question
/// of a name are shared by both, so a name is asked once.
///
/// A value is never put in a text.
pub struct SecretSources {
    with: Sources,
    // `Sources::held`, which can be forgotten while the sources are shared.
    held: Mutex<Env>,
    cache: Mutex<Vec<Arc<Entry>>>,
    kept: Mutex<Vec<Arc<Item>>>,
    now: fn() -> i64,
}

fn no<T>(error: impl Into<String>) -> Result<T, NotFound> {
    Err(NotFound {
        error: error.into(),
        unasked: false,
    })
}

// The result for the bytes that a source gave; `what` is the words for the source, and `more` ends the text of an error.
fn usable(bytes: Vec<u8>, from: &'static str, what: &str, more: &str) -> Got {
    match value_of(bytes) {
        ValueOf::Value(value) => Ok((value.into(), from)),
        ValueOf::Empty => no(format!("{what} is empty{more}")),
        ValueOf::Unusable => no(format!("{what} holds {UNUSABLE_VALUE}{more}")),
    }
}

// The value of a file source: its content. Only a regular file is read, so a named pipe never blocks. The text of a
// failure names no path, only the code of the system.
fn from_file(file: &str) -> Got {
    // Room for a line end of two bytes, as for a command.
    match read_limited_file(file, false, SECRET_MAX_BYTES as u64 + 2) {
        Ok(bytes) => usable(bytes, "file", "the file", ""),
        Err(ReadError::File(problem)) => no(format!("the file {}", problem.0)),
        Err(ReadError::System(error, _)) => {
            let code = error_code(&error).unwrap_or("ERR_INVALID_ARG_VALUE");
            no(format!("the file cannot be read ({code})"))
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SecretSources {
    /// The option `beforeStore` of the JavaScript is left to the caller, who puts it into the `Store` that it gives: such a
    /// call must run once, before the first read of the store, and when it fails, that read must not happen and gives its
    /// error (`StoreRead::Failed`); the next read then calls it again.
    pub fn new(mut with: Sources) -> Self {
        SecretSources {
            held: Mutex::new(std::mem::take(&mut with.held)),
            with,
            cache: Mutex::default(),
            kept: Mutex::default(),
            now: now_ms,
        }
    }

    // Also the terminal: the stop of `start` ends a question through it a moment before its own flag turns, and in Node
    // the whole of a stop runs before the code that asked goes on.
    fn stopped(&self) -> bool {
        self.with.stop.as_ref().is_some_and(|stop| *stop.borrow()) || self.with.terminal.stopped()
    }

    // On the terminal, the command runs inside its lock, as it may ask a question there; without it, outside, as it cannot
    // ask. After a stop, also one that came while it waited for the lock, it runs nothing and gives `stopped`.
    async fn run_command(&self, name: &str, command: &[String], from: &'static str, stopped: String, env: &Env) -> Got {
        let _turn = match self.with.commands_on_terminal {
            true => Some(self.with.terminal.exclusive(false).await),
            false => None,
        };
        if self.stopped() {
            return no(stopped);
        }
        let mut run = SecretRun::new(env);
        run.stop = self.with.stop.clone();
        run.terminal = self.with.commands_on_terminal;
        match run_secret_command(name, command, run).await {
            Ok(value) => Ok((value.into(), from)),
            Err(error) => no(error),
        }
    }

    // After a stop that came while it waited for the terminal, it asks nothing.
    async fn ask_owner(&self, name: &str, about: &str) -> Kept {
        let missing = Kept::Missing { unasked: false };
        if !self.with.ask || !self.with.terminal.can_ask() {
            return Kept::Missing {
                unasked: !self.stopped(),
            };
        }
        let mut turn = self.with.terminal.exclusive(false).await;
        if self.stopped() {
            return missing;
        }
        let prompt = format!("{}{name} for {about} (hidden, Enter to skip): ", self.with.label);
        match turn.ask(&prompt, None).await {
            Typed::Text(text) if !text.is_empty() => Kept::Value(text.into(), "typed"),
            _ => missing,
        }
    }

    // The store is read outside the lock of the terminal: its own unlock takes that when it asks. After a stop it is not
    // read: it could run a keychain program or ask for the passphrase.
    async fn ask_store(&self, item: &Item, about: &str) -> Kept {
        if self.stopped() {
            return Kept::Missing { unasked: false };
        }
        let name = &item.name;
        match self.with.vault.read("secret", name).await {
            StoreRead::Failed { error, .. } => Kept::Failed(error),
            // A whole file cannot be typed into the one-line question.
            StoreRead::Missing if item.whole => Kept::Missing { unasked: false },
            StoreRead::Missing => self.ask_owner(name, about).await,
            StoreRead::Value {
                value: Value::String(value),
                written,
            } if !value.is_empty() => {
                *lock(&item.since) = Some(written);
                Kept::Value(value.into(), "store")
            }
            // ksproxy writes a secret only as a text that is not empty.
            StoreRead::Value { .. } => Kept::Failed(format!(
                "{name}: the remembered value cannot be read; replace it with ksproxy secrets set {name}"
            )),
        }
    }

    // What the store or the question gave, once for each name; a name without a value gets the error text of the caller.
    async fn store_or_question(&self, name: &str, about: &str, entry: &Entry, error: String, whole: bool) -> Got {
        let item = entry.item.get_or_init(|| {
            let mut kept = lock(&self.kept);
            if let Some(item) = kept.iter().find(|item| item.name == name && item.whole == whole) {
                return item.clone();
            }
            let item = Arc::new(Item {
                name: name.to_owned(),
                whole,
                result: OnceCell::new(),
                since: Mutex::default(),
                taken: AtomicBool::new(false),
            });
            kept.push(item.clone());
            item
        });
        match item.result.get_or_init(|| self.ask_store(item, about)).await {
            Kept::Value(value, from) => Ok((value.clone(), from)),
            Kept::Failed(error) => no(error),
            Kept::Missing { unasked } => Err(NotFound {
                error,
                unasked: *unasked,
            }),
        }
    }

    // The four sources of an old field, in order. A value from the store loses one final line end, as that of a source
    // object does: `secrets set --from-file` keeps the file whole.
    async fn find(&self, name: &str, about: &str, entry: &Entry) -> Got {
        let held = lock(&self.held).get(name).filter(|value| !value.is_empty()).cloned();
        if let Some(value) = held {
            return Ok((value.into(), "env"));
        }
        let not_set = format!("{name} is not set");
        if let Some(command) = self.with.commands.get(name) {
            return self
                .run_command(name, command, "command", not_set, &self.with.command_env)
                .await;
        }
        let (value, from) = self.store_or_question(name, about, entry, not_set, false).await?;
        if from != "store" {
            return Ok((value, from));
        }
        let more = format!("; replace it with ksproxy secrets set {name}");
        usable(value.into_bytes(), from, name, &more)
    }

    async fn read_secret(&self, key: &str, about: &str, entry: &Entry, whole: bool) -> Got {
        let set = format!(
            "ksproxy secrets set {key}{}",
            if whole { " --from-file PATH" } else { "" }
        );
        let error = format!("secrets {key} is not set; run {set}");
        let (value, from) = self.store_or_question(key, about, entry, error, whole).await?;
        let more = if from == "store" {
            format!("; replace it with {set}")
        } else {
            String::new()
        };
        usable(value.into_bytes(), from, &format!("secrets {key}"), &more)
    }

    // A variable that is set but empty is not set.
    fn read_env(&self, key: &str) -> Got {
        let held = lock(&self.held).get(key).filter(|value| !value.is_empty()).cloned();
        let Some(value) = held else {
            return no(format!("env {key} is not set"));
        };
        // A byte that is not UTF-8 is read as U+FFFD: the value would be another one than the owner set.
        if value.contains('\u{fffd}') {
            return no(format!("env {key} holds {UNUSABLE_VALUE}"));
        }
        usable(value.into_bytes(), "env", &format!("env {key}"), "")
    }

    async fn read_bash(&self, line: &str) -> Got {
        let mut env = self.with.command_env.clone();
        for name in BASH_SETTINGS {
            env.remove(name);
        }
        let command = ["bash", "-c", line].map(str::to_owned);
        self.run_command("bash", &command, "bash", "bash: stopped".to_owned(), &env)
            .await
    }

    fn entry(&self, id: Id, name: Option<&str>) -> Arc<Entry> {
        let mut cache = lock(&self.cache);
        if let Some(entry) = cache.iter().find(|entry| entry.id == id) {
            return entry.clone();
        }
        let entry = Arc::new(Entry {
            id,
            name: name.map(str::to_owned),
            result: OnceCell::new(),
            item: OnceLock::new(),
            remembered: AtomicBool::new(false),
        });
        cache.push(entry.clone());
        entry
    }

    /// The value of a source object, for the target `about`. Its error names the source, not the field of the inventory
    /// that holds it. `whole`: the secret is a whole file.
    pub async fn read(&self, source: &Source, about: &str, whole: bool) -> Result<Found, NotFound> {
        let (id, name) = match source {
            Source::Secret(key) if whole => (Id::Whole(key.clone()), Some(key.as_str())),
            Source::Secret(key) | Source::Env(key) => (Id::Source(source.clone()), Some(key.as_str())),
            Source::File(_) | Source::Bash(_) | Source::Plain(_) => (Id::Source(source.clone()), None),
        };
        let entry = self.entry(id, name);
        let start = || async {
            match source {
                Source::Secret(key) => self.read_secret(key, about, &entry, whole).await,
                Source::Env(key) => self.read_env(key),
                Source::File(file) => from_file(file),
                Source::Bash(line) => self.read_bash(line).await,
                // A plain user name of credentials: no secret.
                Source::Plain(user) => Ok((user.clone().into(), "plain")),
            }
        };
        given(entry.result.get_or_init(start).await)
    }

    /// The value of a name for the target `about`: a variable's name, of an old field, or a reference of `refs`, whose
    /// source is read; its error names the key of `credentials` of `about` first.
    pub async fn lookup(&self, name: &str, about: &str) -> Result<Found, NotFound> {
        let Some((_, reference)) = self.with.refs.iter().find(|(known, _)| known == name) else {
            let entry = self.entry(Id::Name(name.to_owned()), Some(name));
            return given(entry.result.get_or_init(|| self.find(name, about, &entry)).await);
        };
        let own = reference.fields.iter().find(|(asks, _)| asks == about);
        let field = own.map_or(&reference.field, |(_, field)| field);
        let got = self.read(&reference.source, about, reference.whole).await;
        got.map_err(|missing| NotFound {
            error: format!("{field}: {}", missing.error),
            ..missing
        })
    }

    /// Writes the typed values of these names to the store, each at most once, and says what happened, without the value.
    /// Nothing is written once a stop was asked: the write could make the store and ask for a passphrase.
    pub async fn remember<S: AsRef<str>>(&self, wanted: &[S]) {
        for one in wanted {
            let one = one.as_ref();
            let reference = self.with.refs.iter().find(|(known, _)| known == one);
            let id = reference.map_or_else(|| Id::Name(one.to_owned()), |(_, r)| Id::Source(r.source.clone()));
            let found = lock(&self.cache).iter().find(|entry| entry.id == id).cloned();
            let Some(entry) = found else {
                continue;
            };
            // It waits for a lookup that still runs, and starts none. One that was dropped gave nothing: the name is left for
            // the next call.
            let got = entry.result.get_or_try_init(|| async { Err(()) }).await;
            // Marked before the write, so that two calls at once never write a name twice.
            if got.is_err() || entry.remembered.swap(true, Ordering::SeqCst) {
                continue;
            }
            let (Ok(Ok((value, "typed"))), Some(item)) = (got, entry.item.get()) else {
                continue;
            };
            // A name that an old field and a source object share is written once.
            if self.stopped() || item.taken.swap(true, Ordering::SeqCst) {
                continue;
            }
            let mut text = Value::String(value.text().into_owned());
            let written = self.with.vault.write("secret", &item.name, &text).await;
            clear_value(&mut text);
            let line = match written {
                // A stop asked while the store was made or written: the answer is the stop's.
                Err(_) if self.stopped() => continue,
                Err(error) => format!("{} was not remembered: {error}", item.name),
                Ok(()) => {
                    *lock(&item.since) = Some(iso_string((self.now)()));
                    format!("remembered {}", item.name)
                }
            };
            if let Some(say) = &self.with.say {
                say(&line);
            }
        }
    }

    /// Where each name that was looked up has its value from, in the order of the first lookup. A name that has no value,
    /// or whose lookup still runs, is left out: it waits for nothing, asks and reads nothing. `skip` leaves names out: the
    /// variables that hold only a user name. A name of an old field and of a source object is listed once for each place
    /// that its value came from. A file and a bash source have no name.
    pub fn origins<S: AsRef<str>>(&self, skip: &[S]) -> Vec<Origin> {
        let mut out: Vec<Origin> = Vec::new();
        for entry in lock(&self.cache).iter() {
            let (Some(name), Some(Ok((_, source)))) = (&entry.name, entry.result.get()) else {
                continue;
            };
            let skipped = skip.iter().any(|one| secret_name_of(one.as_ref()) == Some(name));
            if skipped || out.iter().any(|one| one.name == *name && one.source == *source) {
                continue;
            }
            out.push(Origin {
                name: name.clone(),
                source,
                since: entry.item.get().and_then(|item| lock(&item.since).clone()),
            });
        }
        out
    }

    /// Forgets the values of the variables (`held.clear()` of start, once its targets are open); a result that was
    /// given stays until `clear`.
    pub fn forget_held(&self) {
        lock(&self.held).clear();
    }

    /// Forgets every result.
    pub fn clear(&self) {
        lock(&self.cache).clear();
        lock(&self.kept).clear();
    }
}

fn given(got: &Got) -> Result<Found, NotFound> {
    match got {
        Ok((value, from)) => Ok(Found {
            value: value.text().into_owned(),
            from: (*from).to_owned(),
        }),
        Err(missing) => Err(missing.clone()),
    }
}
