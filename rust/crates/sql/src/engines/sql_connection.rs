//! src/kinds/engines/sql-connection.js: the parts of a postgres or mysql connection that come from the secrets: the whole
//! connection string from uriEnv, and the user name from userEnv. The target as the inventory and the session record
//! hold it never has a value of a secret.

use super::sql_service::{check_db_host, check_db_name};
use ksp_base::checks::{Checked, InventoryError, check_integer, check_secret_variable};
use ksp_base::connection_string::{
    self as strings, Checks, ConnectionString, Level, MYSQL_STRINGS, POSTGRES_STRINGS, RequireAuth, Strings, Used,
};
use ksp_base::string_target::{LOGINS, STAND_IN_HOST, check_uri_env, hidden_entries};
use ksp_base::traits::Secrets;
use ksp_base::{Env, Object, js};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::fmt;

pub use ksp_base::string_target::NO_CONNECTION;

/// A user name that passes `check_db_name`: the kind checks an entry with userEnv with it in place of user.
const STAND_IN_USER: &str = "user";
const STAND_IN_DATABASE: &str = "database";

/// What a kind reads in a string: its schemes and drivers, its default port, whether it reads the login options of
/// libpq, and whether the host localhost means the local socket file.
struct KindStrings {
    strings: Strings,
    port: u16,
    login_options: bool,
    socket_localhost: bool,
}

fn kind_strings(kind: Option<&Value>) -> Option<KindStrings> {
    match kind?.as_str()? {
        "postgres" => Some(KindStrings {
            strings: POSTGRES_STRINGS,
            port: 5432,
            login_options: true,
            socket_localhost: false,
        }),
        "mysql" => Some(KindStrings {
            strings: MYSQL_STRINGS,
            port: 3306,
            login_options: false,
            socket_localhost: true,
        }),
        _ => None,
    }
}

/// localhost in any letter case, also with a trailing dot.
fn is_localhost(host: &str) -> bool {
    host.strip_suffix('.').unwrap_or(host).eq_ignore_ascii_case("localhost")
}

/// The parts of a variable's name between "_" that make it a name of a password, which never belongs in userEnv.
const SECRET_NAME_PARTS: [&str; 5] = ["PASS", "PASSWORD", "PWD", "SECRET", "TOKEN"];

const CHANNEL_BINDING_UNKNOWN: &str =
    " sets the option channel_binding to a value that ksproxy does not know; use require, prefer or disable";
const REQUIRE_AUTH_UNKNOWN: &str = " sets the option require_auth to a value that ksproxy does not know; list password, md5, gss, sspi, scram-sha-256 or none, each once, with a \"!\" in front of all of them or of none";
const GSS_REQUIRED: &str = " sets the option gssencmode to require, which ksproxy does not take from a string; for an encrypted connection set \"tls\" on the target";

// What a string asks for that an entry does not give, when it does not name tls.
const TLS_ASKED_REQUIRE: &str =
    " asks for TLS; set \"tls\": \"require\" on the target, or name \"tls\" yourself to accept less";
const TLS_ASKED_VERIFY: &str = " asks for TLS with a checked certificate; set \"tls\": \"verify\" on the target, or name \"tls\" yourself to accept less";
const TLS_ASKED_CA_FILE: &str = " asks for TLS with a certificate checked against a CA file; set \"tls\": \"verify\" and \"caFile\" on the target, or name \"tls\" yourself to accept less";
const TLS_ASKED_MYSQL_REQUIRE: &str = " asks for TLS; set \"tls\": \"require\" (the MariaDB client needs \"verify\")";
const TLS_ASKED_MYSQL_REQUIRE_TUNNEL: &str =
    " asks for TLS; set \"tls\": \"require\", or \"prefer\" with the MariaDB client";
const TLS_ASKED_MYSQL_VERIFY_TUNNEL: &str = " asks for TLS; a checked certificate is not possible through a tunnel; name \"tls\": \"require\" or \"prefer\" to accept less";

/// The value of a secret that a field of a target names, which is any value in a session file that was edited.
fn secret<'a>(secrets: &'a Env, name: Option<&Value>) -> Option<&'a str> {
    secrets
        .get(&name.map_or_else(|| "undefined".to_owned(), js::to_text))
        .map(String::as_str)
}

fn shown(value: Option<&Value>) -> String {
    value.map_or_else(|| "undefined".to_owned(), js::to_text)
}

fn is_null(value: Option<&Value>) -> bool {
    value.is_some_and(Value::is_null)
}

/// The text of a string whose TLS options ask for more than the tls of an entry that does not name it, or None.
fn tls_refusal(read: &ConnectionString, target: &Object, tunnel: bool) -> Option<&'static str> {
    let asked = strings::tls_asked(read);
    if asked.level == Level::Unknown {
        return Some(strings::TLS_UNKNOWN);
    }
    let needs_ca = asked.ca_file && is_null(target.get("caFile"));
    // What the tls of the entry gives; nothing that a level reaches for any other value.
    let given = match target.get("tls").and_then(Value::as_str) {
        Some("prefer") => Some(Level::Nothing),
        Some("require") => Some(Level::Require),
        Some("verify") => Some(Level::Verify),
        _ => None,
    };
    if given.is_some_and(|given| asked.level <= given) && !needs_ca {
        return None;
    }
    let mysql = target.get("kind").and_then(Value::as_str) == Some("mysql");
    Some(if asked.level == Level::Verify {
        match () {
            () if mysql && tunnel => TLS_ASKED_MYSQL_VERIFY_TUNNEL,
            () if needs_ca => TLS_ASKED_CA_FILE,
            () => TLS_ASKED_VERIFY,
        }
    } else if !mysql {
        TLS_ASKED_REQUIRE
    } else if tunnel {
        TLS_ASKED_MYSQL_REQUIRE_TUNNEL
    } else if target.get("client").and_then(Value::as_str) == Some("mariadb") {
        // The MariaDB client cannot require TLS without a check, so its way is verify.
        TLS_ASKED_VERIFY
    } else {
        TLS_ASKED_MYSQL_REQUIRE
    })
}

/// The read string without the TLS options that the kind used: none when the entry names tls; else all, but a CA file
/// that the caFile of the entry replaces, which the note then names.
fn without_used_tls(mut read: ConnectionString, target: &Object) -> ConnectionString {
    if target.get("tlsNamed").is_some_and(js::is_truthy) {
        return read;
    }
    let replaces = !is_null(target.get("caFile"));
    read.options.retain(|option| {
        let replaced = replaces && strings::is_ca_file_option(&option.key) && !option.value.is_empty();
        !strings::is_tls_option(&option.key) || replaced
    });
    read
}

/// What the options of a string add to a connection.
struct Options {
    channel_binding: bool,
    require_auth: Option<String>,
    notes: Vec<String>,
}

/// The options of a string. An entry that names tls wins, also a weaker one; else they are compared with its tls. On
/// postgres channel_binding=require and a require_auth that can be read are kept, gssencmode=require is refused; on
/// mysql these three are not used.
fn string_options(
    read: ConnectionString,
    own: &KindStrings,
    target: &Object,
    name: &str,
    tunnel: bool,
) -> Result<Options, String> {
    let refuse = |text: &str| Err(strings::describe(name, text));
    if !target.get("tlsNamed").is_some_and(js::is_truthy)
        && let Some(text) = tls_refusal(&read, target, tunnel)
    {
        return refuse(text);
    }
    let libpq = own.login_options;
    let binding = if libpq {
        strings::channel_binding(&read)
    } else {
        Level::Nothing
    };
    if binding == Level::Unknown {
        return refuse(CHANNEL_BINDING_UNKNOWN);
    }
    let auth = if libpq {
        strings::require_auth(&read)
    } else {
        RequireAuth::Nothing
    };
    if auth == RequireAuth::Unknown {
        return refuse(REQUIRE_AUTH_UNKNOWN);
    }
    if libpq && strings::gss_required(&read) {
        return refuse(GSS_REQUIRED);
    }
    let require_auth = match auth {
        RequireAuth::Require(methods) => Some(methods),
        _ => None,
    };
    let used = Used {
        tls: false,
        channel_binding: binding == Level::Require,
        require_auth: require_auth.is_some(),
    };
    let note = strings::unused_note(&strings::unused_options(&without_used_tls(read, target), used));
    Ok(Options {
        channel_binding: used.channel_binding,
        require_auth,
        notes: note.iter().map(|note| strings::describe(name, note)).collect(),
    })
}

/// The checks of the written fields, which every part of a string passes, also one that the entry overrides.
fn read_string(text: &str, own: &KindStrings) -> Result<ConnectionString, String> {
    let host = |value: &str| check_db_host(Some(&value.into()), "").map(drop).map_err(|e| e.0);
    let port = |value: u16| {
        let checked = check_integer(Some(&value.into()), Value::Null, 1, 65535, "port");
        checked.map(drop).map_err(|e| e.0)
    };
    let name =
        |field: &'static str| move |value: &str| check_db_name(Some(&value.into()), field).map(drop).map_err(|e| e.0);
    let (user, database) = (name("user"), name("database"));
    let checks = Checks {
        host: Some(&host),
        port: Some(&port),
        user: Some(&user),
        database: Some(&database),
    };
    strings::read_connection_string(text, &own.strings, &checks)
}

/// The parts of a connection that the secrets give, to put over the target, and the password when the part gives one.
#[derive(Default)]
struct Part {
    fields: Vec<(&'static str, Value)>,
    password: Option<String>,
    notes: Vec<String>,
}

/// The host, port, database and user from uriEnv, and the password. A part that the entry names wins; the string's own
/// part is checked all the same. A part that neither gives is an error; an empty password counts as none, so that the
/// client never looks for a stored one. Without passwordEnv the filled target names uriEnv as its passwordEnv.
fn uri_part(target: &Object, secrets: &Env, tunnel: bool) -> Result<Part, String> {
    let Some(uri_env) = target.get("uriEnv") else {
        return Ok(Part::default());
    };
    let name = js::to_text(uri_env);
    let Some(own) = kind_strings(target.get("kind")) else {
        return Err("Cannot read properties of undefined (reading 'strings')".to_owned());
    };
    let text = secret(secrets, Some(uri_env)).unwrap_or_default();
    let read = read_string(text, &own).map_err(|error| strings::describe(&name, &error))?;
    let refuse = |text: &str| Err(strings::describe(&name, text));
    if own.socket_localhost && is_localhost(&read.host) && !tunnel {
        return refuse(strings::NO_SERVER);
    }
    let (host, port, user) = (read.host.clone(), read.port, read.user.clone());
    let (password, database) = (read.password.clone(), read.database.clone());
    let options = string_options(read, &own, target, &name, tunnel)?;
    let user_named = !is_null(target.get("user")) || target.contains_key("userEnv");
    if !user_named && user.is_empty() {
        return refuse(strings::NO_USER);
    }
    let password_env = target.get("passwordEnv");
    let password = if is_null(password_env) {
        Some(password)
    } else {
        secret(secrets, password_env).map(str::to_owned)
    };
    if password.as_deref() == Some("") {
        return refuse(strings::NO_PASSWORD);
    }
    let database = target
        .get("database")
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or_else(|| database.into());
    if database == "" {
        return refuse(strings::NO_DATABASE);
    }
    let mut fields = vec![
        ("host", json!(host)),
        ("port", json!(port.unwrap_or(own.port))),
        ("database", database),
    ];
    if !user_named {
        fields.push(("user", user.into()));
    }
    let password_env = password_env.filter(|value| !value.is_null()).unwrap_or(uri_env);
    fields.push(("passwordEnv", password_env.clone()));
    if options.channel_binding {
        fields.push(("channelBinding", "require".into()));
    }
    if let Some(methods) = options.require_auth {
        fields.push(("requireAuth", methods.into()));
    }
    Ok(Part {
        fields,
        password,
        notes: options.notes,
    })
}

/// The user from userEnv, checked as a written user; its error names the variable, never its value.
fn user_part(target: &Object, secrets: &Env, check_user: &CheckUser<'_>) -> Result<Part, String> {
    let Some(user_env) = target.get("userEnv") else {
        return Ok(Part::default());
    };
    let value = secret(secrets, Some(user_env)).map(Value::from);
    let user = check_user(value.as_ref(), &format!("{}: user", js::to_text(user_env))).map_err(|e| e.0)?;
    Ok(Part {
        fields: vec![("user", user.into())],
        ..Part::default()
    })
}

/// The target that a connection uses, with the parts filled from the secrets, and the password.
pub struct Made {
    pub target: Object,
    pub password: Option<String>,
    /// Texts for the owner, such as the options of a string that are not used.
    pub notes: Vec<String>,
}

// The password and the filled target, which can hold the user of a string, are never printed.
impl fmt::Debug for Made {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Made {{ target: ***, password: ***, notes: {} }}", self.notes.len())
    }
}

/// The kind's check of a user name from userEnv: the value, and the field of the message.
pub type CheckUser<'a> = dyn Fn(Option<&Value>, &str) -> Checked<String> + 'a;

/// `connectionOf`: `tunnel` says that the target has one, which changes only a text.
pub fn connection_of(target: &Object, secrets: &Env, tunnel: bool) -> Result<Made, String> {
    connection_with(target, secrets, tunnel, check_db_name)
}

/// `connection_of` with the kind's check of a user name.
pub fn connection_with(
    target: &Object,
    secrets: &Env,
    tunnel: bool,
    check_user: impl Fn(Option<&Value>, &str) -> Checked<String>,
) -> Result<Made, String> {
    let mut filled = target.clone();
    let mut password = None;
    let mut notes = Vec::new();
    for user in [false, true] {
        let part = if user {
            user_part(&filled, secrets, &check_user)?
        } else {
            uri_part(&filled, secrets, tunnel)?
        };
        for (field, value) in part.fields {
            filled.insert(field.to_owned(), value);
        }
        password = part.password.or(password);
        notes.extend(part.notes);
    }
    let password = password.or_else(|| secret(secrets, filled.get("passwordEnv")).map(str::to_owned));
    Ok(Made {
        target: filled,
        password,
        notes,
    })
}

/// Whether the connection of this target comes from the secrets, in part or whole.
pub fn from_secrets(target: &Object) -> bool {
    target.contains_key("uriEnv") || target.contains_key("userEnv")
}

/// The user of the string that the filled target connects as, and its printed forms, or none: when the entry names user
/// or userEnv, the string's own user is not the one that connects.
fn string_user_forms(target: &Object, filled: &Object, printed_forms: impl Fn(&str) -> Vec<String>) -> Vec<String> {
    if !is_null(target.get("user")) || target.contains_key("userEnv") {
        return Vec::new();
    }
    let user = shown(filled.get("user"));
    let mut forms = vec![user.clone()];
    for form in printed_forms(&user) {
        if !forms.contains(&form) {
            forms.push(form);
        }
    }
    forms
}

/// What the inner kind gets: the filled target, and the secrets with the hidden parts of the string and the password
/// under the passwordEnv of that target.
pub struct Inner<'a> {
    pub target: Cow<'a, Object>,
    pub secrets: Cow<'a, Env>,
    pub notes: Vec<String>,
}

pub fn inner_of<'a>(
    target: &'a Object,
    secrets: &'a Env,
    printed_forms: impl Fn(&str) -> Vec<String>,
    tunnel: bool,
    check_user: impl Fn(Option<&Value>, &str) -> Checked<String>,
) -> Result<Inner<'a>, String> {
    let made = connection_with(target, secrets, tunnel, check_user)?;
    if !from_secrets(target) {
        return Ok(Inner {
            target: Cow::Borrowed(target),
            secrets: Cow::Borrowed(secrets),
            notes: made.notes,
        });
    }
    let mut all = secrets.clone();
    if let Some(uri_env) = target.get("uriEnv") {
        let text = secret(secrets, Some(uri_env)).unwrap_or_default();
        let mut texts = strings::hidden_parts(text, &printed_forms);
        texts.extend(string_user_forms(target, &made.target, &printed_forms));
        all.extend(hidden_entries(&js::to_text(uri_env), &texts));
    }
    let password_env = shown(made.target.get("passwordEnv"));
    match made.password {
        Some(password) => all.insert(password_env, password),
        None => all.remove(&password_env),
    };
    Ok(Inner {
        target: Cow::Owned(made.target),
        secrets: Cow::Owned(all),
        notes: made.notes,
    })
}

/// The text of the address of a target whose string or user comes from a variable, which names the variable and no part
/// of the string; None for any other.
pub fn named_address(target: &Object, database_key: &str) -> Option<String> {
    let user_env = target.get("userEnv");
    if let Some(uri_env) = target.get("uriEnv") {
        let uri_env = js::to_text(uri_env);
        return Some(match user_env {
            None => format!("connection string from {uri_env}"),
            Some(user_env) => format!("connection string from {uri_env}, user from {}", js::to_text(user_env)),
        });
    }
    let user_env = js::to_text(user_env?);
    let field = |key: &str| shown(target.get(key));
    Some(format!(
        "user from {user_env} at {}:{}/{}",
        field("host"),
        field("port"),
        field(database_key)
    ))
}

/// The user of an entry that takes it from a variable, after the rules of the entry, else None. A name of a password is
/// refused, so that a password swapped into userEnv never goes to the client as the user name.
fn check_user_env(entry: &Object, place: &str) -> Checked<Option<String>> {
    let Some(value) = entry.get("userEnv") else {
        return Ok(None);
    };
    let refuse = |text: String| Err(InventoryError(format!("{place}: {text}")));
    if entry.contains_key("user") {
        return refuse("give user or userEnv, not both".to_owned());
    }
    let user_env = check_secret_variable(value, &format!("{place}: userEnv"), "the user name")?;
    if entry.get("passwordEnv").and_then(Value::as_str) == Some(&user_env) {
        return refuse(
            "userEnv: names the same variable as passwordEnv; the user name and the password each need a variable of their own"
                .to_owned(),
        );
    }
    if user_env.split('_').any(|part| SECRET_NAME_PARTS.contains(&part)) {
        return refuse(format!(
            "userEnv: {user_env} is named like a password; a password belongs in passwordEnv, and userEnv names the variable of the user name"
        ));
    }
    Ok(Some(user_env))
}

/// `validate` with uriEnv and userEnv: `inner` checks the entry with stand-ins in their place, and the target gets null
/// where a secret fills it. `reads` is the key of the kind and its field of the database. A kind that reads no
/// connection string keeps uriEnv in the entry, so that it is refused as an unknown key.
pub fn validate(
    entry: &Object,
    place: &str,
    (kind, database_key): (&str, &str),
    inner: impl FnOnce(&Object) -> Checked<Object>,
) -> Checked<Object> {
    let named = check_user_env(entry, place)?;
    let reads_string = kind_strings(Some(&Value::from(kind))).is_some();
    let uri = if reads_string {
        check_uri_env(entry, place, &LOGINS)?
    } else {
        None
    };
    if named.is_none() && uri.is_none() {
        return inner(entry);
    }
    let mut rest = entry.clone();
    rest.shift_remove("userEnv");
    if reads_string {
        rest.shift_remove("uriEnv");
    }
    let mut stand_in = rest.clone();
    let mut put = |key: &str, value: Value| {
        stand_in.insert(key.to_owned(), value);
    };
    match &uri {
        None => put("user", STAND_IN_USER.into()),
        Some(uri) => {
            let or = |key: &str, stand_in: &str| {
                rest.get(key)
                    .filter(|v| !v.is_null())
                    .cloned()
                    .unwrap_or_else(|| stand_in.into())
            };
            put("host", STAND_IN_HOST.into());
            put("user", or("user", STAND_IN_USER));
            put("database", or("database", STAND_IN_DATABASE));
            put("passwordEnv", or("passwordEnv", &uri.uri_env));
        }
    }
    let mut checked = inner(&stand_in)?;
    let database = checked.get(database_key).cloned().unwrap_or(Value::Null);
    let user = checked.get("user").cloned().unwrap_or(Value::Null);
    let mut put = |key: &str, value: Value| {
        checked.insert(key.to_owned(), value);
    };
    if let Some(user_env) = named {
        put("user", Value::Null);
        put("userEnv", user_env.into());
    }
    if let Some(uri) = uri {
        put("host", Value::Null);
        put("port", Value::Null);
        let kept = |key: &str, value: Value| if rest.contains_key(key) { value } else { Value::Null };
        put("database", kept("database", database));
        put("user", kept("user", user));
        put("passwordEnv", rest.get("passwordEnv").cloned().unwrap_or(Value::Null));
        put("uriEnv", uri.uri_env.into());
        put("tlsNamed", uri.tls_named.into());
    }
    Ok(checked)
}

/// `secrets`: the variables of the string and of the user before those of the kind, which names no null one.
pub fn secrets(target: &Object, inner: Secrets) -> Secrets {
    let own: Vec<String> = ["uriEnv", "userEnv"]
        .iter()
        .filter_map(|key| target.get(*key))
        .map(js::to_text)
        .collect();
    if own.is_empty() {
        return inner;
    }
    let mut env = own;
    env.extend(inner.env);
    Secrets {
        env,
        files: inner.files,
        users: target.get("userEnv").map(js::to_text).into_iter().collect(),
        ..Secrets::default()
    }
}

/// The variables whose values the core does not hide in the output of a call: the user name.
pub fn shown_secrets(target: &Object) -> Vec<String> {
    target.get("userEnv").map(js::to_text).into_iter().collect()
}

/// The forms of the password, and for a string every text that `hidden_parts` gives. `own` gives the forms of the kind
/// for the password of passwordEnv.
pub fn hidden_forms(
    target: &Object,
    secrets: &Env,
    printed_forms: impl Fn(&str) -> Vec<String>,
    own: impl FnOnce() -> Vec<String>,
) -> Vec<String> {
    let Some(uri_env) = target.get("uriEnv") else {
        return own();
    };
    let mut forms = if is_null(target.get("passwordEnv")) {
        Vec::new()
    } else {
        own()
    };
    let text = secret(secrets, Some(uri_env)).unwrap_or_default();
    forms.extend(strings::hidden_parts(text, printed_forms));
    forms
}
