//! The global token of the network listener (src/token.js): one for every project. Only its SHA-256 is kept, in
//! token.json; the token itself is given back once, by `new_token`, and is never written to a file, a log or a message
//! here.

use ksp_base::{Env, Object, js, paths, time};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::FileExt;
use subtle::ConstantTimeEq;

#[cfg(test)]
mod tests;

/// What every token starts with.
pub const TOKEN_PREFIX: &str = "ksp_";
/// How long a token is good for.
pub const TOKEN_DAYS: i64 = 365;
/// How long before its end the terminal of expose warns.
pub const WARN_DAYS: i64 = 30;
/// The last use is written at most once in this time.
pub const USE_WRITE_MS: i64 = 60_000;
/// The size of token.json, always: every write pads the text with spaces to it, so a reader in another process never
/// sees the file grow or shrink, and so never reads a cut text. The largest record there can be needs fewer bytes.
pub const TOKEN_FILE_BYTES: usize = 512;

const TOKEN_BYTES: usize = 32;
// How many times `revoke_token` reads the file and tries again when a new token came in between.
const REVOKE_TRIES: usize = 3;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const UNKNOWN_ADDRESS: &str = "unknown";

/// A new token. Its text goes to the owner once; `Debug` hides it.
pub struct Token(String);

impl Token {
    /// The token itself.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(***)")
    }
}

/// The record of token.json: the times as `toISOString` writes them.
#[derive(Clone, PartialEq, Eq)]
pub struct Record {
    sha256: [u8; 32],
    pub created: String,
    pub expires: String,
    pub revoked: Option<String>,
    /// When the token was last used, and from which address.
    pub last_used: Option<(String, String)>,
}

// Without the digest, which no text shows either.
impl std::fmt::Debug for Record {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Record")
            .field("sha256", &"***")
            .field("created", &self.created)
            .field("expires", &self.expires)
            .field("revoked", &self.revoked)
            .field("last_used", &self.last_used)
            .finish()
    }
}

/// The state of the token, with its record when the file holds one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// There is no file.
    None,
    /// The file cannot be read, or it is not a record.
    Unreadable,
    Ok(Record),
    Revoked(Record),
    Expired(Record),
}

impl State {
    /// The word of the JavaScript.
    pub fn word(&self) -> &'static str {
        match self {
            State::None => "none",
            State::Unreadable => "unreadable",
            State::Ok(_) => "ok",
            State::Revoked(_) => "revoked",
            State::Expired(_) => "expired",
        }
    }

    pub fn record(&self) -> Option<&Record> {
        match self {
            State::None | State::Unreadable => None,
            State::Ok(record) | State::Revoked(record) | State::Expired(record) => Some(record),
        }
    }
}

/// What the listener does with a token. Only `Ok` lets the request in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    Missing,
    Wrong,
    Revoked,
    Expired,
    Unreadable,
}

/// What `revoke_token` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Revoke {
    Revoked,
    /// It was revoked before; its date stays.
    Already,
    /// There is no token.
    None,
    /// The file is not changed.
    Unreadable,
}

/// The file of the token.
pub fn token_path(env: &Env) -> Result<String, String> {
    Ok(js::path::join(&[&paths::listen_dir(env)?, "token.json"]))
}

/// The SHA-256 of a text.
pub fn digest_of(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

// The day of a time kept in the file, as YYYY-MM-DD in UTC.
fn day_of(time: &str) -> String {
    js::slice(time, 0, Some(10))
}

// A time exactly as `toISOString` writes it.
fn time_in(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    (time::iso_string(time::date_ms(value)?) == text).then(|| text.to_owned())
}

fn ms_of(time: &str) -> i64 {
    // `time_in` let it in, so it is a time; one that is none would have ended long ago.
    time::date_ms(&time.into()).unwrap_or(i64::MIN)
}

// A client address as the file keeps it: 1 to 64 printable ASCII characters, no space.
fn is_address(text: &str) -> bool {
    (1..=64).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_graphic())
}

// The bytes of a digest of 64 lower-case hex characters.
fn digest_in(text: &str) -> Option<[u8; 32]> {
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let mut digest = [0; 32];
    if text.len() != 64 {
        return None;
    }
    for (byte, pair) in digest.iter_mut().zip(text.as_bytes().chunks_exact(2)) {
        *byte = digit(*pair.first()?)? * 16 + digit(*pair.get(1)?)?;
    }
    Some(digest)
}

fn hex_of(digest: &[u8; 32]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Record {
    // The record as token.json holds it, the digest too: for the file alone.
    fn to_json(&self) -> Value {
        let (last_used, last_address) = self.last_used.clone().unzip();
        json!({
            "version": 1,
            "sha256": hex_of(&self.sha256),
            "created": self.created,
            "expires": self.expires,
            "revoked": self.revoked,
            "lastUsed": last_used,
            "lastAddress": last_address,
        })
    }

    // JSON with two spaces and a new line, then spaces up to `bytes`, which JSON allows. Every field is ASCII. Not with
    // a width of `format!`, which takes 65,535 at most and panics past it: the file can be of any size.
    fn text(&self, bytes: usize) -> String {
        let mut text = js::stringify_pretty(&self.to_json()) + "\n";
        text.extend(std::iter::repeat_n(' ', bytes.saturating_sub(text.len())));
        text
    }
}

// The record in the text of token.json, with only the keys it knows; None when the text is not exactly one: a digest of
// 64 lower-case hex characters, the times as `toISOString` writes them, and the last use with its address, both or none.
fn parse_record(text: &str) -> Option<Record> {
    let raw = js::parse(text).ok()?;
    let raw: &Object = raw.as_object()?;
    if raw.get("version")?.as_f64()? != 1.0 {
        return None;
    }
    let time_or_null = |key: &str| match raw.get(key)? {
        Value::Null => Some(None),
        value => time_in(value).map(Some),
    };
    let last_used = match (time_or_null("lastUsed")?, raw.get("lastAddress")?) {
        (None, Value::Null) => None,
        (Some(time), Value::String(address)) if is_address(address) => Some((time, address.clone())),
        _ => return None,
    };
    Some(Record {
        sha256: digest_in(raw.get("sha256")?.as_str()?)?,
        created: time_in(raw.get("created")?)?,
        expires: time_in(raw.get("expires")?)?,
        revoked: time_or_null("revoked")?,
        last_used,
    })
}

// Why a read of token.json gave no record.
enum NoRecord {
    // There is no file.
    None,
    Unreadable,
}

fn read_record(env: &Env) -> Result<Record, NoRecord> {
    let file = token_path(env).map_err(|_| NoRecord::Unreadable)?;
    let bytes = fs::read(file).map_err(|error| match error.kind() {
        ErrorKind::NotFound => NoRecord::None,
        _ => NoRecord::Unreadable,
    })?;
    parse_record(&String::from_utf8_lossy(&bytes)).ok_or(NoRecord::Unreadable)
}

// Writes a new file at token.json, of `TOKEN_FILE_BYTES` bytes. `keep` is asked just before the rename; false leaves
// the file as it was, and the result is false.
fn write_record(env: &Env, record: &Record, keep: impl FnOnce() -> bool) -> Result<bool, String> {
    paths::ensure_dir(&paths::listen_dir(env)?)?;
    paths::write_file_atomic(&token_path(env)?, record.text(TOKEN_FILE_BYTES).as_bytes(), keep)
}

/// Makes a new token, which replaces the one before at once, and gives it back. Only its digest is written. `now` is in
/// milliseconds since 1970, here and below.
pub fn new_token(env: &Env, now: i64) -> Result<Token, String> {
    let random = paths::random_bytes(TOKEN_BYTES).map_err(|error| js::system_error(&error, "getentropy", &[]))?;
    // base64url
    let random = js::base64_encode(&random).replace('+', "-").replace('/', "_");
    let token = Token(format!("{TOKEN_PREFIX}{}", random.trim_end_matches('=')));
    let record = Record {
        sha256: digest_of(&token.0),
        created: time::iso_string(now),
        expires: time::iso_string(now + TOKEN_DAYS * DAY_MS),
        revoked: None,
        last_used: None,
    };
    write_record(env, &record, || true)?;
    Ok(token)
}

/// The state of the token now. A revoked token is revoked even once expired.
pub fn token_state(env: &Env, now: i64) -> State {
    match read_record(env) {
        Err(NoRecord::None) => State::None,
        Err(NoRecord::Unreadable) => State::Unreadable,
        Ok(record) if record.revoked.is_some() => State::Revoked(record),
        Ok(record) if now >= ms_of(&record.expires) => State::Expired(record),
        Ok(record) => State::Ok(record),
    }
}

/// Whether two digests are the same, compared in constant time; false for two of different lengths.
pub fn same_digest(a: &[u8], b: &[u8]) -> bool {
    a.ct_eq(b).into()
}

/// What the listener does with the text after "Bearer ". The file is read on every call, so a revoke or a new token
/// from any process counts at once. A wrong token is wrong whatever the state of the file, so only the holder of the
/// token learns that it was revoked or expired.
pub fn check_token(env: &Env, presented: Option<&str>, now: i64) -> Verdict {
    let Some(presented) = presented.filter(|text| !text.is_empty()) else {
        return Verdict::Missing;
    };
    let state = token_state(env, now);
    let is_it = |record: &Record| same_digest(&digest_of(presented), &record.sha256);
    match &state {
        State::None | State::Unreadable => Verdict::Unreadable,
        State::Ok(record) | State::Revoked(record) | State::Expired(record) if !is_it(record) => Verdict::Wrong,
        State::Ok(_) => Verdict::Ok,
        State::Revoked(_) => Verdict::Revoked,
        State::Expired(_) => Verdict::Expired,
    }
}

/// Writes when and from where the token was last used, at most once per `USE_WRITE_MS`; whether it wrote. It writes in
/// place, into the file it opened and read, and never through a new file: a revoke or a new token from another process
/// puts a new file at token.json, so a write that comes after it lands in the old file, which is no longer token.json,
/// and can never undo it. The new text has exactly the length of the old one, so no old character is left after it and
/// the size of the file never changes; a text that would not fit is not written.
pub fn note_use(env: &Env, address: Option<&str>, now: i64) -> bool {
    let write = || {
        let path = token_path(env).ok()?;
        let mut file = OpenOptions::new().read(true).write(true).open(path).ok()?;
        let mut old = Vec::new();
        file.read_to_end(&mut old).ok()?;
        let record = parse_record(&String::from_utf8_lossy(&old))?;
        if let Some((last, _)) = &record.last_used
            && (now - ms_of(last)).abs() < USE_WRITE_MS
        {
            return None;
        }
        let address = address.filter(|text| is_address(text)).unwrap_or(UNKNOWN_ADDRESS);
        let used = Record {
            last_used: Some((time::iso_string(now), address.to_owned())),
            ..record
        };
        let text = used.text(old.len());
        (text.len() == old.len())
            .then(|| file.write_all_at(text.as_bytes(), 0).ok())
            .flatten()
    };
    write().is_some()
}

/// Revokes the token. Just before its rename it reads the file again: when the digest there is not the one it read
/// first, such as after a new token from the terminal of expose, it starts over, so it never puts back an old record over a
/// new one. The third try revokes the record it read without that check. A new token made in the short time between the
/// last read and the rename is lost: the file then holds a revoked record, so it fails closed.
pub fn revoke_token(env: &Env, now: i64) -> Result<Revoke, String> {
    revoke_with(env, now, || read_record(env))
}

fn revoke_with(env: &Env, now: i64, mut read: impl FnMut() -> Result<Record, NoRecord>) -> Result<Revoke, String> {
    let mut tries = 1;
    loop {
        let record = match read() {
            Err(NoRecord::None) => return Ok(Revoke::None),
            Err(NoRecord::Unreadable) => return Ok(Revoke::Unreadable),
            Ok(record) if record.revoked.is_some() => return Ok(Revoke::Already),
            Ok(record) => record,
        };
        let revoked = Record {
            revoked: Some(time::iso_string(now)),
            ..record
        };
        let keep = || tries >= REVOKE_TRIES || read().is_ok_and(|now| now.sha256 == revoked.sha256);
        if write_record(env, &revoked, keep)? {
            return Ok(Revoke::Revoked);
        }
        tries += 1;
    }
}

/// The lines that ksproxy token prints: the dates of the record, never the token or its digest.
pub fn token_lines(record: &Record, now: i64) -> Vec<String> {
    let ends = if now >= ms_of(&record.expires) {
        "expired"
    } else {
        "expires"
    };
    vec![
        format!("created {}", day_of(&record.created)),
        format!("{ends} {}", day_of(&record.expires)),
        format!("revoked {}", record.revoked.as_deref().map_or("no".into(), day_of)),
        record
            .last_used
            .as_ref()
            .map_or("last used never".into(), |(time, address)| {
                format!("last used {} from {address}", day_of(time))
            }),
    ]
}

/// The warning of the terminal of expose in the last `WARN_DAYS` days before the token expires.
pub fn expiry_warning(record: &Record, now: i64) -> Option<String> {
    let left = ms_of(&record.expires) - now;
    let soon = record.revoked.is_none() && left > 0 && left <= WARN_DAYS * DAY_MS;
    soon.then(|| {
        let day = day_of(&record.expires);
        format!("the token expires on {day}; type new-token to replace it")
    })
}
