//! src/vault-access.js: making and unlocking the store. Its key comes from the keychain or from a passphrase, and is
//! made or unlocked at most once for each `VaultAccess`; vault/key.json says which way. The passphrase, the key and
//! anything made from them are never shown, written in the clear, put in an error text or given to a program as an
//! argument.

use crate::cleared::Cleared;
use crate::keychain::{Loaded, Program, keychain_load, keychain_program, keychain_save};
use crate::vault::{
    Listed, StoreError, VaultError, item_file, list_items, read_item, remove_item, seal, unseal, write_item,
};
use ksp_base::js::{self, path};
use ksp_base::paths::{PLATFORM, ensure_dir, random_bytes, random_hex, root_state_dir, vault_dir};
use ksp_base::store_file::{UNREADABLE, read_file_of_store};
use ksp_base::time::now_ms;
use ksp_base::traits::{Boxed, OwnerTerminal, Store, StoreRead, Turn, Typed};
use ksp_base::{Env, Object};
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

#[cfg(test)]
mod tests;

pub const LOCKED: &str = "the store is locked";
pub const LOCKED_NO_TERMINAL: &str = "the store is locked: no terminal to ask for the passphrase";
pub const LOCKED_UNREACHABLE: &str = "the store is locked: the keychain cannot be reached here";
pub const LOCKED_NO_KEY: &str = "the store is locked: the keychain does not hold its key";
pub const LOCKED_BAD_FILE: &str = "the store is locked: vault/key.json cannot be read";
pub const ASK_PASSPHRASE: &str = "passphrase of the ksproxy store (hidden): ";
pub const WRONG_PASSPHRASE: &str = "wrong passphrase";
pub const ASK_NEW_PASSPHRASE: &str = "new passphrase for the ksproxy store (hidden): ";
pub const ASK_AGAIN: &str = "the same passphrase again (hidden): ";
pub const PASSPHRASES_DIFFER: &str = "the two passphrases differ";
pub const NEEDS_PASSPHRASE: &str = "the store needs a passphrase";
pub const STORE_NOT_MADE: &str = "the store cannot be made: vault/key.json cannot be written";
pub const STORE_NOT_WRITTEN: &str = "the store cannot be written";
pub const STORE_NOT_READ: &str = "the store cannot be read";

/// The numbers of scrypt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Numbers {
    pub n: u32,
    pub r: u32,
    pub p: u32,
}

/// The numbers for a new store. They are written in key.json, so that they can be raised later.
pub const SCRYPT: Numbers = Numbers { n: 1 << 17, r: 8, p: 1 };

const VERSION: u32 = 1;
const KEY_BYTES: usize = 32;
const SALT_BYTES: usize = 16;
const ACCOUNT_BYTES: usize = 8;
// The tries of a passphrase, and the rounds of the two questions when the store is made.
const TRIES: usize = 3;
// How soon a stop is seen while a key is computed, which takes up to about two seconds.
const LOOK: Duration = Duration::from_millis(50);

// What key.json says. No Debug: the wrapped key is not shown.
enum Record {
    Keychain {
        program: Program,
        account: String,
        check: Value,
    },
    Passphrase {
        numbers: Numbers,
        salt: Vec<u8>,
        key: Value,
    },
}

// What `seal` gives, for the kind `file`.
fn sealed(record: &Object, field: &str, file: &str) -> Option<Value> {
    let sealed = record.get(field)?;
    let parts = ["nonce", "data", "tag"].iter().all(|part| sealed[part].is_string());
    (parts && sealed["format"] == 1 && sealed["file"] == file).then(|| sealed.clone())
}

// N is a power of two from 2^10 to 2^18, r 1 to 8, p 1 to 2, and the salt 16 bytes in base64. The upper limits keep one
// try of a passphrase to about two seconds and 256 MiB, so that a key.json written by someone else cannot make start
// wait or run out of memory.
fn scrypt_of(value: &Value) -> Option<(Numbers, Vec<u8>)> {
    let number = |field: &str, low: u32, high: u32| {
        let number = u32::try_from(value[field].as_u64()?).ok()?;
        (low..=high).contains(&number).then_some(number)
    };
    let n = number("N", 1 << 10, 1 << 18).filter(|n| n.is_power_of_two())?;
    let (r, p) = (number("r", 1, 8)?, number("p", 1, 2)?);
    let salt = value["salt"].as_str().filter(|salt| js::is_base64(salt))?;
    let salt = js::base64_decode(salt);
    (salt.len() == SALT_BYTES).then_some((Numbers { n, r, p }, salt))
}

// `/^store-[0-9a-f]{16}$/`
fn is_account(text: &str) -> bool {
    let digits = text.strip_prefix("store-").unwrap_or_default();
    digits.len() == 2 * ACCOUNT_BYTES && digits.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

// A key.json that this version can unlock.
fn record_of(value: &Value) -> Option<Record> {
    let record = value.as_object().filter(|_| value["version"] == VERSION)?;
    match value["unlock"].as_str()? {
        "keychain" => Some(Record::Keychain {
            program: Program::of(value["program"].as_str()?)?,
            // The JavaScript tests the text of whatever stands there.
            account: Some(js::to_text(&value["account"])).filter(|text| is_account(text))?,
            check: sealed(record, "check", "check")?,
        }),
        "passphrase" => {
            let (numbers, salt) = scrypt_of(&value["scrypt"])?;
            let key = sealed(record, "key", "key")?;
            Some(Record::Passphrase { numbers, salt, key })
        }
        _ => None,
    }
}

// The scrypt of Node refuses N = 2^(16 * r) or more, which the package does not: a store opens in both or in neither.
fn node_takes(numbers: Numbers) -> bool {
    numbers.n.ilog2() < 16 * numbers.r
}

// The key that scrypt derives. It computes for up to two seconds, off the threads of the runtime; when the caller is
// dropped it goes on to its end, and what it made is cleared.
async fn derive(passphrase: Cleared, numbers: Numbers, salt: Vec<u8>) -> Option<Cleared> {
    if !node_takes(numbers) {
        return None;
    }
    let work = move || {
        let key = scrypt_key(&passphrase, &salt, numbers);
        overwrite_stack();
        key
    };
    tokio::task::spawn_blocking(work).await.ok()?
}

// Not inlined, so that all it puts on the stack is below the frame of its caller, where `overwrite_stack` writes.
#[inline(never)]
fn scrypt_key(passphrase: &[u8], salt: &[u8], numbers: Numbers) -> Option<Cleared> {
    let log_n = u8::try_from(numbers.n.ilog2()).ok()?;
    let params = scrypt::Params::new(log_n, numbers.r, numbers.p).ok()?;
    let mut key = vec![0; KEY_BYTES];
    scrypt::scrypt(passphrase, salt, &params, &mut key).ok()?;
    Some(Cleared::new(key))
}

// The packages of scrypt leave the passphrase on the stack, as the key block of their HMAC, and the thread lives on:
// this writes zeros over what the calls before it used (tests/wipe.rs looks for it).
#[inline(never)]
fn overwrite_stack() {
    let mut used = [0_u8; 32 * 1024];
    std::hint::black_box(&mut used);
}

// What `work` gives, or None as soon as a stop ended the block of questions.
async fn while_open<T>(turn: &mut dyn Turn, work: impl Future<Output = T>) -> Option<T> {
    let mut work = pin!(work);
    loop {
        let got = tokio::time::timeout(LOOK, &mut work).await;
        if turn.ended() {
            return None;
        }
        if let Ok(got) = got {
            return Some(got);
        }
    }
}

// A typed passphrase, None for a cancel. One that is too long counts as an empty one.
fn typed(answer: Typed) -> Option<Cleared> {
    match answer {
        Typed::Text(text) => Some(text.into()),
        Typed::TooLong => Some(Cleared::new(Vec::new())),
        Typed::Cancelled => None,
    }
}

// The error of a write or a remove as a fixed text, which holds no value, name, path or code.
fn store_error(error: StoreError) -> String {
    match error {
        StoreError::Vault(VaultError(text)) => text.to_owned(),
        StoreError::System(_) => STORE_NOT_WRITTEN.to_owned(),
    }
}

enum Published {
    /// key.json is this record.
    Made,
    /// Another maker was first.
    Lost,
    /// The folder, the temporary file or the link could not be made.
    Failed,
}

fn linked(link: io::Result<()>) -> Published {
    match link.map_err(|error| error.kind()) {
        Ok(()) => Published::Made,
        Err(ErrorKind::AlreadyExists) => Published::Lost,
        Err(_) => Published::Failed,
    }
}

/// A secret of the store, without its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remembered {
    pub name: String,
    /// When it was written.
    pub since: String,
}

/// What the tests set, and nobody else.
#[derive(Clone, Copy)]
pub struct Settings {
    pub platform: &'static str,
    pub now: fn() -> i64,
    /// The numbers for a new store.
    pub scrypt: Numbers,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            platform: PLATFORM,
            now: now_ms,
            scrypt: SCRYPT,
        }
    }
}

type Key = Result<Arc<Cleared>, &'static str>;

/// The store of a run. A future of it that is dropped, at a question or at a keychain
/// program, gives the terminal back and keeps nothing: the next call begins anew.
pub struct VaultAccess {
    env: Env,
    terminal: Arc<dyn OwnerTerminal>,
    settings: Settings,
    dir: String,
    key_path: String,
    // Held by the one call that makes or unlocks the key; the others wait for what it gives.
    working: tokio::sync::Mutex<()>,
    // The key or the error, kept for the life of this object, or until `forget_lock` drops a kept `LOCKED`.
    settled: Mutex<Option<Key>>,
}

impl VaultAccess {
    /// `env` is also the environment of the keychain programs: the caller took the credentials out of it. It fails only
    /// where there is no home folder.
    pub fn new(env: Env, terminal: Arc<dyn OwnerTerminal>) -> Result<Self, String> {
        Self::with(env, terminal, Settings::default())
    }

    /// `new` with other settings.
    pub fn with(env: Env, terminal: Arc<dyn OwnerTerminal>, settings: Settings) -> Result<Self, String> {
        let dir = vault_dir(&env)?;
        Ok(VaultAccess {
            key_path: path::join(&[&dir, "key.json"]),
            env,
            terminal,
            settings,
            dir,
            working: tokio::sync::Mutex::default(),
            settled: Mutex::default(),
        })
    }

    // A guard for the tests, in debug builds only. Their stores are in temporary folders, and a Mac has `security`
    // under any HOME, so such a store needs a stand-in named in KSPROXY_SECURITY. Asked on every system, so that a
    // test that lacks it fails on Linux too.
    #[cfg(debug_assertions)]
    fn no_real_keychain_in_a_test(&self) {
        let own = std::env::temp_dir().to_string_lossy().into_owned();
        let temporary = [
            "/tmp/",
            "/private/tmp/",
            "/var/folders/",
            "/private/var/folders/",
            own.as_str(),
        ]
        .iter()
        .any(|start| self.dir.starts_with(start));
        assert!(
            !temporary
                || self
                    .env
                    .get("KSPROXY_SECURITY")
                    .is_some_and(|program| !program.is_empty()),
            "a test would reach the real keychain: give its environment KSPROXY_SECURITY, a stand-in or a path with no program"
        );
    }

    /// True when something is at the place of key.json, also when it cannot be looked at.
    pub fn exists(&self) -> bool {
        fs::symlink_metadata(&self.key_path).map_or_else(|error| error.kind() != ErrorKind::NotFound, |_| true)
    }

    // The record of key.json, or None when it is gone, not a regular file, too large, not JSON or not a record.
    fn read_record(&self) -> Option<Record> {
        let bytes = read_file_of_store(&self.key_path).ok()??;
        record_of(&js::parse(&String::from_utf8_lossy(&bytes)).ok()?)
    }

    fn settled(&self) -> Option<Key> {
        self.settled.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    // The key or the error: unlocked when key.json is there, else made; once for this object.
    async fn key(&self) -> Key {
        let _working = self.working.lock().await;
        if let Some(settled) = self.settled() {
            return settled;
        }
        let got = if self.exists() {
            self.unlock().await
        } else {
            self.make().await
        };
        let got = got.map(Arc::new);
        *self.settled.lock().unwrap_or_else(PoisonError::into_inner) = Some(got.clone());
        got
    }

    async fn unlock(&self) -> Result<Cleared, &'static str> {
        match self.read_record().ok_or(LOCKED_BAD_FILE)? {
            Record::Keychain {
                program,
                account,
                check,
            } => self.unlock_by_keychain(program, &account, &check).await,
            Record::Passphrase { numbers, salt, key } => self.unlock_by_passphrase(numbers, &salt, &key).await,
        }
    }

    async fn unlock_by_keychain(
        &self,
        program: Program,
        account: &str,
        check: &Value,
    ) -> Result<Cleared, &'static str> {
        #[cfg(debug_assertions)]
        self.no_real_keychain_in_a_test();
        if keychain_program(&self.env, self.settings.platform) != Some(program) {
            return Err(LOCKED_UNREACHABLE);
        }
        let key = match keychain_load(program, account, &self.env).await {
            Loaded::Text(text) => Cleared::new(js::base64_decode(&text.text())),
            Loaded::Missing => return Err(LOCKED_NO_KEY),
            Loaded::Unreachable => return Err(LOCKED_UNREACHABLE),
        };
        unseal(&key, check).map_err(|_| LOCKED_NO_KEY)?;
        Ok(key)
    }

    // Up to three tries in one block of hidden questions: the terminal keeps raw mode from the first question to the end
    // of the turn, so nothing typed while a key is computed is echoed.
    async fn unlock_by_passphrase(&self, numbers: Numbers, salt: &[u8], key: &Value) -> Result<Cleared, &'static str> {
        if !self.terminal.can_ask() {
            return Err(LOCKED_NO_TERMINAL);
        }
        if !node_takes(numbers) {
            return Err(LOCKED_BAD_FILE);
        }
        let mut turn = self.terminal.exclusive(true).await;
        for _ in 0..TRIES {
            let passphrase = typed(turn.ask(ASK_PASSPHRASE, None).await).ok_or(LOCKED)?;
            let derived = while_open(&mut *turn, derive(passphrase, numbers, salt.to_vec())).await;
            let derived = derived.flatten().ok_or(LOCKED)?;
            match unseal(&derived, key) {
                Ok(key) if key.len() == KEY_BYTES => return Ok(key),
                Ok(_) => return Err(LOCKED_BAD_FILE),
                Err(_) => turn.note(WRONG_PASSPHRASE),
            }
        }
        Err(LOCKED)
    }

    // The new passphrase, typed twice the same, in at most three rounds of one block.
    async fn ask_new_passphrase(&self) -> Result<Cleared, &'static str> {
        if !self.terminal.can_ask() {
            return Err(LOCKED_NO_TERMINAL);
        }
        let mut turn = self.terminal.exclusive(true).await;
        for _ in 0..TRIES {
            let first = typed(turn.ask(ASK_NEW_PASSPHRASE, None).await).ok_or(LOCKED)?;
            if first.is_empty() {
                turn.note(NEEDS_PASSPHRASE);
                continue;
            }
            let second = typed(turn.ask(ASK_AGAIN, None).await).ok_or(LOCKED)?;
            if turn.ended() {
                break;
            }
            if first == second {
                return Ok(first);
            }
            turn.note(PASSPHRASES_DIFFER);
        }
        Err(LOCKED)
    }

    // Writes the record as key.json, only when there is none: through a temporary file and a hard link, which fails when
    // key.json is already there.
    fn publish(&self, record: &Value) -> Published {
        let made = root_state_dir(&self.env)
            .and_then(|root| ensure_dir(&root))
            .and_then(|()| ensure_dir(&self.dir));
        let (Ok(()), Ok(suffix)) = (made, random_hex(6)) else {
            return Published::Failed;
        };
        let temporary = format!("{}.{}.{suffix}.tmp", self.key_path, std::process::id());
        let Ok(mut file) = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
        else {
            return Published::Failed;
        };
        let text = format!("{}\n", js::stringify(record));
        let written = file.write_all(text.as_bytes());
        let published = linked(written.and_then(|()| fs::hard_link(&temporary, &self.key_path)));
        fs::remove_file(&temporary).ok();
        published
    }

    // A new key, kept by the keychain when one answers with what was saved, else a second new key wrapped with a new
    // passphrase. When another maker wrote key.json first, this key is dropped and that store is unlocked. Nothing is
    // made after a stop.
    async fn make(&self) -> Result<Cleared, &'static str> {
        #[cfg(debug_assertions)]
        self.no_real_keychain_in_a_test();
        let go_on = || if self.terminal.stopped() { Err(LOCKED) } else { Ok(()) };
        let kept = match keychain_program(&self.env, self.settings.platform) {
            Some(program) => {
                let key = new_key()?;
                let account = format!("store-{}", random_hex(ACCOUNT_BYTES).map_err(|_| STORE_NOT_MADE)?);
                let text = Cleared::from(js::base64_encode(&key));
                keychain_save(program, &account, &text.text(), &self.env).await;
                go_on()?;
                let loaded = keychain_load(program, &account, &self.env).await;
                go_on()?;
                let same = loaded == Loaded::Text(text);
                same.then_some((program, account, key))
            }
            None => None,
        };
        let (record, key) = match kept {
            Some((program, account, key)) => {
                let check = seal(&key, "check", b"").map_err(|_| STORE_NOT_MADE)?;
                let record = json!({
                    "version": VERSION, "unlock": "keychain", "program": program.name(), "account": account, "check": check,
                });
                (record, key)
            }
            None => {
                let passphrase = self.ask_new_passphrase().await?;
                // A new key: the one above may have reached the keychain, and a passphrase store must not leave its key
                // there.
                let key = new_key()?;
                let salt = random_bytes(SALT_BYTES).map_err(|_| STORE_NOT_MADE)?;
                let numbers = self.settings.scrypt;
                let derived = derive(passphrase, numbers, salt.clone()).await.ok_or(LOCKED)?;
                let record = json!({
                    "version": VERSION,
                    "unlock": "passphrase",
                    "scrypt": {"N": numbers.n, "r": numbers.r, "p": numbers.p, "salt": js::base64_encode(&salt)},
                    "key": seal(&derived, "key", &key).map_err(|_| STORE_NOT_MADE)?,
                });
                (record, key)
            }
        };
        go_on()?;
        match self.publish(&record) {
            Published::Made => Ok(key),
            Published::Lost => self.unlock().await,
            Published::Failed => Err(STORE_NOT_MADE),
        }
    }

    /// True when a read would ask for the passphrase: key.json is a passphrase record and this object holds neither the
    /// key nor a kept failure (also while its first question waits). It reads key.json only and asks nothing.
    pub fn needs_passphrase(&self) -> bool {
        self.settled().is_none() && matches!(self.read_record(), Some(Record::Passphrase { .. }))
    }

    /// Drops a kept `LOCKED`, three wrong passphrases or a cancelled question, so that the next use asks again. The key
    /// and the other texts are kept, and so is an unlock that still runs.
    pub fn forget_lock(&self) {
        let mut settled = self.settled.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*settled, Some(Err(LOCKED))) {
            *settled = None;
        }
    }

    /// The remembered thing of this type (`secret` or `login`) and name.
    pub async fn read(&self, kind: &str, name: &str) -> StoreRead {
        let failed = |error: &str| StoreRead::Failed {
            error: error.to_owned(),
            damaged: false,
        };
        if !self.exists() {
            return StoreRead::Missing;
        }
        let key = match self.key().await {
            Ok(key) => key,
            Err(error) => return failed(error),
        };
        match read_item(&self.dir, &key, kind, name) {
            Ok(None) => StoreRead::Missing,
            Ok(Some(mut item)) => StoreRead::Value {
                value: item.take_value(),
                written: std::mem::take(&mut item.written),
            },
            // The folder or the file that the file system does not let it read is no damaged value.
            Err(VaultError(UNREADABLE)) => failed(STORE_NOT_READ),
            Err(_) => match kind {
                "secret" => failed(&format!(
                    "{name}: the remembered value cannot be read; replace it with ksproxy secrets set {name}"
                )),
                "login" => StoreRead::Failed {
                    error: format!("the remembered login of {name} cannot be read; the next login replaces it"),
                    damaged: true,
                },
                _ => failed(&format!("{name}: the remembered value cannot be read")),
            },
        }
    }

    /// Writes a thing, and makes the store when there is none.
    pub async fn write(&self, kind: &str, name: &str, value: &Value) -> Result<(), String> {
        let key = self.key().await?;
        if self.terminal.stopped() {
            return Err(LOCKED.to_owned());
        }
        write_item(&self.dir, &key, kind, name, value, (self.settings.now)()).map_err(store_error)
    }

    /// Removes a thing. True when there was one.
    pub async fn remove(&self, kind: &str, name: &str) -> Result<bool, String> {
        if !self.exists() {
            return Ok(false);
        }
        let key = self.key().await?;
        remove_item(&self.dir, &key, kind, name).map_err(store_error)
    }

    /// Every remembered thing, and the names of the damaged files.
    pub async fn list(&self) -> Result<Listed, String> {
        if !self.exists() {
            return Ok(Listed::default());
        }
        let key = self.key().await?;
        list_items(&self.dir, &key).map_err(|_| STORE_NOT_READ.to_owned())
    }

    /// The secrets of the store, sorted by name: none when there is no store, None when this object does not hold the key
    /// or the folder cannot be read. It never asks, never calls a program and never makes the store.
    pub fn names_if_open(&self) -> Option<Vec<Remembered>> {
        if !self.exists() {
            return Some(Vec::new());
        }
        let key = self.settled()?.ok()?;
        let listed = list_items(&self.dir, &key).ok()?;
        let items = listed.items.iter();
        let secrets = items.filter(|item| item.kind == "secret");
        Some(
            secrets
                .map(|item| Remembered {
                    name: item.name.clone(),
                    since: item.written.clone(),
                })
                .collect(),
        )
    }

    /// The file of a thing. It makes the store when there is none.
    pub async fn item_path(&self, kind: &str, name: &str) -> Result<String, String> {
        let key = self.key().await?;
        let file = item_file(&key, kind, name).map_err(|VaultError(text)| text.to_owned())?;
        path::resolve(&[&self.dir, &file]).map_err(|_| STORE_NOT_WRITTEN.to_owned())
    }
}

impl Store for VaultAccess {
    fn read<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, StoreRead> {
        Box::pin(self.read(kind, name))
    }

    fn write<'a>(&'a self, kind: &'a str, name: &'a str, value: &'a Value) -> Boxed<'a, Result<(), String>> {
        Box::pin(self.write(kind, name, value))
    }

    fn item_path<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, Result<String, String>> {
        Box::pin(self.item_path(kind, name))
    }
}

fn new_key() -> Result<Cleared, &'static str> {
    random_bytes(KEY_BYTES).map(Cleared::new).map_err(|_| STORE_NOT_MADE)
}
