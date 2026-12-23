//! src/vault.js: the encrypted files of the store, in the folder `paths::vault_dir`: one small file for each remembered
//! thing. Every function takes the key of the store, 32 bytes, from its caller. A value, a name or the key is never in
//! an error text, and never written anywhere but in the encrypted part of a file.

use crate::cleared::Cleared;
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit};
use hmac::{Hmac, Mac};
use ksp_base::js::{self, path};
use ksp_base::paths::{ensure_dir, random_bytes, write_file_atomic};
use ksp_base::shared::too_deep;
use ksp_base::store_file::{NOT_REGULAR, read_file_of_store};
use ksp_base::time::iso_string;
use serde_json::{Value, json};
use sha2::Sha256;
use std::fs;
use std::io::{self, ErrorKind};

#[cfg(test)]
mod tests;

const FORMAT: u32 = 1;
// What a sealed file is: a remembered thing, the wrapped key of key.json, or the check value of key.json.
const FILES: [&str; 3] = ["item", "key", "check"];
// The types of a remembered thing: a secret, or a browser login.
const TYPES: [&str; 2] = ["secret", "login"];
const KEY_BYTES: usize = 32;
const NONCE_BYTES: usize = 12;
const TAG_BYTES: usize = 16;
// `js::parse` reads less than 128 levels, and the entry around the value is one of them.
const MAX_VALUE_DEPTH: usize = 126;

const NOT_SEALED: VaultError = VaultError("not a sealed file of the store");
const NOT_OPENED: VaultError = VaultError("the file does not open with the key of the store");
const NOT_JSON: VaultError = VaultError("the file is not JSON");
const NOT_ENTRY: VaultError = VaultError("the file is not an entry of the store");
const UNKNOWN_FILE: VaultError = VaultError("an unknown kind of sealed file");
const BAD_KEY: VaultError = VaultError("the key of the store is not 32 bytes");
const UNKNOWN_TYPE: VaultError = VaultError("an unknown type of entry");

/// Any problem of a file of the store: damaged, changed, of another key, or unreadable. Its text is a fixed one, which
/// holds no value, no name, no path and no part of the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VaultError(pub &'static str);

/// Why the store could not be written, changed or listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    Vault(VaultError),
    /// An error of the system, in the words of Node. It can hold a path: never shown.
    System(String),
}

impl From<VaultError> for StoreError {
    fn from(error: VaultError) -> Self {
        StoreError::Vault(error)
    }
}

/// A remembered thing. A secret, which is a text, is overwritten at the drop, but where `take_value` gave it on.
#[derive(Clone, PartialEq)]
pub struct Item {
    /// `secret` or `login`.
    pub kind: String,
    pub name: String,
    /// Any JSON value.
    pub value: Value,
    /// When it was written, as `toISOString` gives it.
    pub written: String,
}

impl Item {
    /// The value, for one who keeps it.
    pub fn take_value(&mut self) -> Value {
        self.value.take()
    }
}

impl Drop for Item {
    fn drop(&mut self) {
        if let Value::String(secret) = self.value.take() {
            drop(Cleared::from(secret));
        }
    }
}

impl std::fmt::Debug for Item {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Item({} {}, value ***, {})", self.kind, self.name, self.written)
    }
}

/// The remembered things, sorted by type then name, and the names of the damaged files.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listed {
    pub items: Vec<Item>,
    pub damaged: Vec<String>,
}

fn check_key(key: &[u8]) -> Result<(), VaultError> {
    if key.len() == KEY_BYTES { Ok(()) } else { Err(BAD_KEY) }
}

// The additional data of a sealed file: its header, so that a changed kind does not open.
fn header(file: &str) -> String {
    format!("ksproxy vault {FORMAT} {file}")
}

/// Encrypts `plain` with AES-256-GCM under `key`, with a fresh random nonce and the header of `file` as additional data.
/// The value is the JSON of the file.
pub fn seal(key: &[u8], file: &str, plain: &[u8]) -> Result<Value, StoreError> {
    let mut nonce = [0; NONCE_BYTES];
    let random = random_bytes(NONCE_BYTES).map_err(|error| StoreError::System(error.to_string()))?;
    nonce.copy_from_slice(&random);
    Ok(seal_with(key, file, plain, nonce)?)
}

// A nonce must never be used twice with one key: only `seal` and the tests call this.
fn seal_with(key: &[u8], file: &str, plain: &[u8], nonce: [u8; NONCE_BYTES]) -> Result<Value, VaultError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| BAD_KEY)?;
    if !FILES.contains(&file) {
        return Err(UNKNOWN_FILE);
    }
    let aad = header(file);
    let payload = Payload {
        msg: plain,
        aad: aad.as_bytes(),
    };
    // It fails only for a text of more than 64 GiB.
    let both = cipher.encrypt(&nonce.into(), payload).map_err(|_| NOT_SEALED)?;
    let (data, tag) = both.split_at(plain.len());
    Ok(json!({
        "format": FORMAT,
        "file": file,
        "nonce": js::base64_encode(&nonce),
        "data": js::base64_encode(data),
        "tag": js::base64_encode(tag),
    }))
}

/// The plain bytes of a sealed value. The format and the kind are checked first, and nothing decrypted is given before
/// the tag is checked.
pub fn unseal(key: &[u8], sealed: &Value) -> Result<Cleared, VaultError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| BAD_KEY)?;
    let part = |name: &str| {
        let text = sealed.get(name)?.as_str()?;
        js::is_base64(text).then(|| js::base64_decode(text))
    };
    let file = sealed
        .get("file")
        .and_then(Value::as_str)
        .filter(|file| FILES.contains(file));
    let format = sealed.get("format") == Some(&FORMAT.into());
    let (Some(file), true, Some(nonce), Some(mut both), Some(tag)) =
        (file, format, part("nonce"), part("data"), part("tag"))
    else {
        return Err(NOT_SEALED);
    };
    let nonce = <[u8; NONCE_BYTES]>::try_from(nonce).map_err(|_| NOT_SEALED)?;
    if tag.len() != TAG_BYTES {
        return Err(NOT_SEALED);
    }
    both.extend(tag);
    let aad = header(file);
    let payload = Payload {
        msg: &both,
        aad: aad.as_bytes(),
    };
    let plain = cipher.decrypt(&nonce.into(), payload).map_err(|_| NOT_OPENED)?;
    Ok(Cleared::new(plain))
}

fn hmac(key: &[u8], text: &[u8]) -> Cleared {
    // An HMAC takes a key of any length.
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key).unwrap_or_else(|_| unreachable!());
    mac.update(text);
    Cleared::new(mac.finalize().into_bytes().to_vec())
}

// The file name without its end: a hash with a key derived from the key of the store.
fn hashed_name(key: &[u8], kind: &str, name: &str) -> String {
    let name_key = hmac(key, b"ksproxy vault names");
    let hash = hmac(&name_key, format!("{kind}\n{name}").as_bytes());
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The file name of a remembered thing, so that a name cannot be guessed from the folder.
pub fn item_file(key: &[u8], kind: &str, name: &str) -> Result<String, VaultError> {
    check_key(key)?;
    if !TYPES.contains(&kind) {
        return Err(UNKNOWN_TYPE);
    }
    Ok(format!("{}.json", hashed_name(key, kind, name)))
}

// `/^[0-9a-f]{64}\.json$/`: key.json, the temporary files of `write_file_atomic` and any other name do not match.
fn is_item_file(name: &str) -> bool {
    let digits = name.strip_suffix(".json").unwrap_or_default();
    digits.len() == 64 && digits.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

// The entry in the bytes of the file `file_name`: a sealed item of a known type whose type and name give that file name.
// `want` is the type and name asked for: the entry must have exactly those.
fn open_item(key: &[u8], file_name: &str, bytes: &[u8], want: Option<(&str, &str)>) -> Result<Item, VaultError> {
    let sealed = js::parse(&String::from_utf8_lossy(bytes)).map_err(|_| NOT_JSON)?;
    if sealed.get("file") != Some(&"item".into()) {
        return Err(NOT_SEALED);
    }
    let plain = unseal(key, &sealed)?;
    let Ok(Value::Object(mut entry)) = js::parse(&plain.text()) else {
        return Err(NOT_ENTRY);
    };
    let (Some(Value::String(kind)), Some(Value::String(name)), Some(value), Some(Value::String(written))) = (
        entry.shift_remove("type"),
        entry.shift_remove("name"),
        entry.shift_remove("value"),
        entry.shift_remove("written"),
    ) else {
        return Err(NOT_ENTRY);
    };
    let item = Item {
        kind,
        name,
        value,
        written,
    };
    let own = item_file(key, &item.kind, &item.name).is_ok_and(|file| file == file_name);
    if !own || want.is_some_and(|want| want != (&item.kind, &item.name)) {
        return Err(NOT_ENTRY);
    }
    Ok(item)
}

// Refuses a place that holds something other than a file or a link, such as a folder: nothing is written or removed
// there. False: nothing is there.
fn check_place(file: &str) -> Result<bool, StoreError> {
    match fs::symlink_metadata(file) {
        Ok(found) if found.is_file() || found.is_symlink() => Ok(true),
        Ok(_) => Err(VaultError(NOT_REGULAR).into()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(StoreError::System(js::system_error(&error, "lstat", &[file]))),
    }
}

// A text as `JSON.stringify` writes it, put at the end of `out`, which has room for it: a value is copied nowhere else.
fn push_json_text(out: &mut Vec<u8>, text: &str) {
    const HEX: [u8; 16] = *b"0123456789abcdef";
    out.push(b'"');
    for byte in text.bytes() {
        let escape = match byte {
            b'"' | b'\\' => byte,
            0x08 => b'b',
            0x09 => b't',
            0x0a => b'n',
            0x0c => b'f',
            0x0d => b'r',
            0..0x20 => {
                out.extend(b"\\u00");
                out.extend([HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]]);
                continue;
            }
            _ => {
                out.push(byte);
                continue;
            }
        };
        out.extend([b'\\', escape]);
    }
    out.push(b'"');
}

// The entry as it is sealed, in one buffer that never grows, so that no part of a secret stays in memory that was given
// back.
fn entry_text(kind: &str, name: &str, value: &Value, now: i64) -> Cleared {
    // A login is an object: its text is made beside the buffer.
    let (secret, other) = match value {
        Value::String(text) => (text.as_str(), Cleared::new(Vec::new())),
        value => ("", js::stringify(value).into()),
    };
    // A byte of a text takes six at most, as in `\u0000`.
    let room = 6 * (kind.len() + name.len() + secret.len()) + other.len() + 100;
    let mut out = Vec::with_capacity(room);
    out.extend(b"{\"type\":");
    push_json_text(&mut out, kind);
    out.extend(b",\"name\":");
    push_json_text(&mut out, name);
    out.extend(b",\"value\":");
    if other.is_empty() {
        push_json_text(&mut out, secret);
    } else {
        out.extend(&*other);
    }
    out.extend(b",\"written\":");
    push_json_text(&mut out, &iso_string(now));
    out.push(b'}');
    debug_assert!(out.len() <= room);
    Cleared::new(out)
}

/// Writes one remembered thing, replacing the one of the same type and name: the root state folder and `dir` are made
/// private first, and the file is written through a temporary file and a rename. `now` is in milliseconds since 1970.
/// A value that would be too deep to be read again is refused.
pub fn write_item(dir: &str, key: &[u8], kind: &str, name: &str, value: &Value, now: i64) -> Result<(), StoreError> {
    let file = path::join(&[dir, &item_file(key, kind, name)?]);
    if too_deep(value, MAX_VALUE_DEPTH) {
        return Err(NOT_ENTRY.into());
    }
    let sealed = seal(key, "item", &entry_text(kind, name, value, now))?;
    ensure_dir(&path::dirname(dir)).map_err(StoreError::System)?;
    ensure_dir(dir).map_err(StoreError::System)?;
    check_place(&file)?;
    let text = format!("{}\n", js::stringify(&sealed));
    write_file_atomic(&file, text.as_bytes(), || true).map_err(StoreError::System)?;
    Ok(())
}

/// The remembered thing of this type and name, or None when its file is not there.
pub fn read_item(dir: &str, key: &[u8], kind: &str, name: &str) -> Result<Option<Item>, VaultError> {
    let file_name = item_file(key, kind, name)?;
    let bytes = read_file_of_store(&path::join(&[dir, &file_name])).map_err(VaultError)?;
    bytes
        .map(|bytes| open_item(key, &file_name, &bytes, Some((kind, name))))
        .transpose()
}

// A file that went meanwhile is removed too.
fn unlinked(removed: io::Result<()>, file: &str) -> Result<bool, StoreError> {
    match removed {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(StoreError::System(js::system_error(&error, "unlink", &[file])))
        }
        _ => Ok(true),
    }
}

/// Removes the file of this type and name. True when there was one.
pub fn remove_item(dir: &str, key: &[u8], kind: &str, name: &str) -> Result<bool, StoreError> {
    let file = path::join(&[dir, &item_file(key, kind, name)?]);
    if !check_place(&file)? {
        return Ok(false);
    }
    unlinked(fs::remove_file(&file), &file)
}

/// Every remembered thing. Only the names of item files are read; a missing folder is an empty store.
pub fn list_items(dir: &str, key: &[u8]) -> Result<Listed, StoreError> {
    check_key(key)?;
    let mut listed = Listed::default();
    let failed = |error| StoreError::System(js::system_error(&error, "scandir", &[dir]));
    let found = match fs::read_dir(dir) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(listed),
        found => found.map_err(failed)?,
    };
    let mut names = Vec::new();
    for entry in found {
        let name = entry.map_err(failed)?.file_name();
        names.extend(name.to_str().filter(|name| is_item_file(name)).map(str::to_owned));
    }
    names.sort();
    for name in names {
        let read = read_file_of_store(&path::join(&[dir, &name])).map_err(VaultError);
        match read.and_then(|bytes| bytes.map(|bytes| open_item(key, &name, &bytes, None)).transpose()) {
            Ok(item) => listed.items.extend(item),
            Err(_) => listed.damaged.push(name),
        }
    }
    listed
        .items
        .sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| js::compare_units(&a.name, &b.name)));
    Ok(listed)
}
