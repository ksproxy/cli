//! The connection string of a redis target from a variable, `uriEnv` (src/kinds/redis/connection.js): redis:// or
//! rediss://, with the user, the password, the server and the database. The kind gives every part of itself that
//! connects (`tunnelTo`, open, perform, doctor) the filled target; the target of the inventory and of the session record
//! never has a part of the string.

use ksp_base::connection_string::{
    Checks, ConnectionString, Level, NO_LOGIN, REDIS_STRINGS, TLS_UNKNOWN, USER_WITHOUT_PASSWORD, Used, describe,
    hidden_parts, read_connection_string, tls_asked, unused_note, unused_options,
};
use ksp_base::resp::escape_text;
use ksp_base::string_target::hidden_entries;
use ksp_base::{Env, Object, checks, js};
use serde_json::Value;

/// The default port of redis, for a string without one.
const DEFAULT_PORT: u16 = 6379;
const DB_TEXT: &str = "db: must be an integer from 0 to 65535";

/// The text, after the name of the variable, of a string that asks for TLS when the entry does not name tls.
pub const TLS_ASKED: &str = " asks for TLS; set \"tls\": true on the target, or name \"tls\" yourself to accept less";

/// The target that a connection uses.
pub struct Connection {
    pub target: Object,
    /// The user and the password of the string, under the names the filled target gives them.
    pub values: Vec<(String, String)>,
    pub notes: Vec<String>,
}

/// The variable that the target takes its string from, when it has the field `uriEnv`.
pub fn uri_env(target: &Object) -> Option<String> {
    target.get("uriEnv").map(js::to_text)
}

fn text_of<'a>(secrets: &'a Env, name: &str) -> &'a str {
    secrets.get(name).map_or("", String::as_str)
}

/// The checks of the written fields, which every part of a string passes, also one that the entry overrides.
fn read(text: &str, check_host: &dyn Fn(&str) -> Result<(), String>) -> Result<ConnectionString, String> {
    let port = |value: u16| {
        let checked = checks::check_integer(Some(&value.into()), Value::Null, 1, 65535, "port");
        checked.map(drop).map_err(|e| e.0)
    };
    let database = |value: &str| {
        let digits = (1..=5).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit());
        let number: Option<u32> = digits.then(|| value.parse().ok()).flatten();
        let Some(number) = number else {
            return Err(DB_TEXT.to_owned());
        };
        let checked = checks::check_integer(Some(&number.into()), Value::Null, 0, 65535, "db");
        checked.map(drop).map_err(|e| e.0)
    };
    let check = Checks {
        host: Some(check_host),
        port: Some(&port),
        user: None,
        database: Some(&database),
    };
    read_connection_string(text, &REDIS_STRINGS, &check)
}

/// The target that a connection uses, filled from the string of `uriEnv`, or an error text that names the variable and
/// never a part of the string. The entry wins for each part it names (db, userEnv and passwordEnv). An entry that does
/// not name tls has none, so a string that asks for TLS is refused. A user without a password is refused; a password
/// without a user is sent alone; no login at all gives a note. A target without `uriEnv` is the same object.
pub fn redis_connection(
    target: &Object,
    secrets: &Env,
    check_host: &dyn Fn(&str) -> Result<(), String>,
) -> Result<Connection, String> {
    let Some(name) = uri_env(target) else {
        return Ok(Connection {
            target: target.clone(),
            values: Vec::new(),
            notes: Vec::new(),
        });
    };
    let read = read(text_of(secrets, &name), check_host).map_err(|error| describe(&name, &error))?;
    let tls_named = target.get("tlsNamed").is_some_and(js::is_truthy);
    if !tls_named {
        match tls_asked(&read).level {
            Level::Unknown => return Err(describe(&name, TLS_UNKNOWN)),
            Level::Nothing => {}
            Level::Require | Level::Verify => return Err(describe(&name, TLS_ASKED)),
        }
    }
    let mut values = Vec::new();
    let null = Some(&Value::Null);
    let mut password_env = target.get("passwordEnv").cloned();
    let mut user_env = target.get("userEnv").cloned();
    if password_env.as_ref() == null && !read.password.is_empty() {
        password_env = Some(name.clone().into());
        values.push((name.clone(), read.password.clone()));
    }
    if user_env.as_ref() == null && !read.user.is_empty() {
        if password_env.as_ref() == null {
            return Err(describe(&name, USER_WITHOUT_PASSWORD));
        }
        let user = format!("{name} user");
        user_env = Some(user.clone().into());
        values.push((user, read.user.clone()));
    }
    let used = Used {
        tls: !tls_named,
        ..Used::default()
    };
    let mut unused = unused_options(&read, used);
    // rediss first when the entry names "tls": false: its TLS is not used, as an option that the entry overrides.
    if read.scheme == "rediss" && target.get("tls") == Some(&Value::Bool(false)) {
        unused.known.insert(0, "rediss");
    }
    let mut notes: Vec<String> = unused_note(&unused).iter().map(|note| describe(&name, note)).collect();
    if password_env.as_ref() == null {
        notes.push(describe(&name, NO_LOGIN));
    }
    let mut filled = target.clone();
    let db = target.get("db").filter(|db| !db.is_null()).cloned();
    let database = || read.database.parse::<u32>().unwrap_or(0).into();
    filled.insert("host".into(), read.host.clone().into());
    filled.insert("port".into(), read.port.unwrap_or(DEFAULT_PORT).into());
    filled.insert("db".into(), db.unwrap_or_else(database));
    if let Some(user_env) = user_env {
        filled.insert("userEnv".into(), user_env);
    }
    if let Some(password_env) = password_env {
        filled.insert("passwordEnv".into(), password_env);
    }
    Ok(Connection {
        target: filled,
        values,
        notes,
    })
}

/// The user of the string that the target sends, as it is and escaped, or none: when the entry has userEnv, or the string
/// cannot be read or has no user. Redis hides the user name, as it hides the value of userEnv.
pub fn user_forms(target: &Object, secrets: &Env) -> Vec<String> {
    if target.get("userEnv") != Some(&Value::Null) {
        return Vec::new();
    }
    let name = uri_env(target).unwrap_or_default();
    let read = read_connection_string(text_of(secrets, &name), &REDIS_STRINGS, &Checks::default());
    match read {
        Ok(read) if !read.user.is_empty() => {
            let escaped = escape_text(&read.user);
            let mut forms = vec![read.user];
            if forms.first() != Some(&escaped) {
                forms.push(escaped);
            }
            forms
        }
        _ => Vec::new(),
    }
}

/// The texts to hide for the string of a target other than its user.
pub fn secret_forms(target: &Object, secrets: &Env) -> Vec<String> {
    let name = uri_env(target).unwrap_or_default();
    hidden_parts(text_of(secrets, &name), |value| vec![escape_text(value)])
}

/// Every text to hide for the string of a target.
pub fn string_forms(target: &Object, secrets: &Env) -> Vec<String> {
    let mut forms = secret_forms(target, secrets);
    forms.extend(user_forms(target, secrets));
    forms
}

/// What a connecting part of the kind gets: the filled target, and the secrets with the user and the password of the
/// string and every text to hide under names that are no variable.
pub struct Inner {
    pub target: Object,
    pub secrets: Env,
    pub notes: Vec<String>,
}

pub fn inner(target: &Object, secrets: &Env, check_host: &dyn Fn(&str) -> Result<(), String>) -> Result<Inner, String> {
    let made = redis_connection(target, secrets, check_host)?;
    let mut all = secrets.clone();
    if let Some(name) = uri_env(target) {
        all.extend(hidden_entries(&name, &string_forms(target, secrets)));
        all.extend(made.values);
    }
    Ok(Inner {
        target: made.target,
        secrets: all,
        notes: made.notes,
    })
}
