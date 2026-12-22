//! src/kinds/engines/connection-string.js: reads the connection string of a database target: postgres, mysql and redis.
//! It knows nothing of secrets, targets or inventory files; a kind gives the schemes it takes and the checks of its
//! written fields. One function, `cut`, splits the raw text, and both `read_connection_string` and `hidden_parts` use
//! it, so that the two never disagree on where the password is.
//!
//! The texts. Every text here is meant to follow the name of the variable that held the string, directly: a sentence
//! starts with a space and the text of a part's check with a colon. No text holds any part of the string: only fixed
//! words, the allowed schemes, and option names from fixed lists.

use crate::{js, shared};
use std::fmt;
use std::net::Ipv6Addr;
use std::str::FromStr;

/// The schemes, the drivers that may follow a "+", and whether "jdbc:" may stand in front.
#[derive(Debug, Clone, Copy)]
pub struct Strings {
    pub schemes: &'static [&'static str],
    pub drivers: &'static [&'static str],
    pub jdbc: bool,
}

pub const POSTGRES_STRINGS: Strings = Strings {
    schemes: &["postgres", "postgresql"],
    drivers: &["psycopg", "psycopg2", "asyncpg", "pg8000"],
    jdbc: true,
};
pub const MYSQL_STRINGS: Strings = Strings {
    schemes: &["mysql", "mariadb", "mysql2"],
    drivers: &["pymysql", "mysqldb", "mysqlconnector", "aiomysql", "asyncmy"],
    jdbc: true,
};
pub const REDIS_STRINGS: Strings = Strings {
    schemes: &["redis", "rediss"],
    drivers: &[],
    jdbc: false,
};

/// The longest string, in UTF-8 bytes.
pub const MAX_STRING_BYTES: usize = 8192;

pub const CANNOT_READ: &str = " cannot be read as a connection string; write @ : / ? # % & and + in a user name or password as %40 %3A %2F %3F %23 %25 %26 %2B";
pub const LATER_FORM: &str = " holds a connection string in a form that ksproxy does not read; use a URL, or \"host\" with credentials.user and credentials.password";
pub const SEVERAL_SERVERS: &str = " names several servers; ksproxy connects to one";
pub const NO_SERVER: &str = " names no server that ksproxy can use";
pub const LOGIN_TWICE: &str = " gives a login in two places";
pub const TLS_UNKNOWN: &str = " sets a TLS option that ksproxy cannot read; name \"tls\" on the target";
pub const NO_USER: &str = " names no user; the target needs credentials.user and credentials.password";
pub const NO_PASSWORD: &str = " holds no password; add credentials.password to the target";
pub const NO_DATABASE: &str = " names no database; add \"database\" to the target";
pub const USER_WITHOUT_PASSWORD: &str = " names a user without a password; add credentials.password to the target";
pub const NO_LOGIN: &str = " holds no login";

/// Items joined as English: "a", "a or b", "a, b or c".
fn listed<S: AsRef<str>>(items: &[S], word: &str) -> String {
    let items: Vec<&str> = items.iter().map(AsRef::as_ref).collect();
    match items.split_last() {
        None => String::new(),
        Some((only, [])) => (*only).to_owned(),
        Some((last, rest)) => format!("{} {word} {last}", rest.join(", ")),
    }
}

/// The text for a string whose scheme is not one of `schemes`.
pub fn other_scheme(schemes: &[&str]) -> String {
    let forms: Vec<String> = schemes.iter().map(|s| format!("{s}://")).collect();
    format!(
        " does not hold a connection string that starts with {}",
        listed(&forms, "or")
    )
}

/// The text for an option that would change the server, the login or the database; `name` is from the fixed list.
pub fn option_refused(name: &str) -> String {
    format!(" sets the option {name}, which ksproxy does not take from a string")
}

/// The whole text: the name of the variable, then a text of this file.
pub fn describe(name: &str, result: &str) -> String {
    format!("{name}{result}")
}

/// The name of an option, or its value, as names are compared: without case, "-" and "_".
pub fn option_key(name: &str) -> String {
    js::lower(name).replace(['-', '_'], "")
}

/// Options that would change the server, the login or the database, by the name that is printed.
const SERVER_OPTIONS: &[&str] = &[
    "host",
    "hostaddr",
    "port",
    "user",
    "username",
    "password",
    "dbname",
    "database",
    "databaseName",
    "db",
    "service",
    "passfile",
    "options",
    "socket",
    "unixSocket",
    "pghost",
    "pgport",
    "pgdbname",
    "servicefile",
    "localSocket",
    "pipe",
    "namedPipe",
    "protocol",
    "sslhostname",
];

/// The options that a note on unused options may name. Any other name is only counted: in a broken string it could be a
/// piece of the password. One spelling per key.
const KNOWN_OPTIONS: &[&str] = &[
    "schema",
    "connection_limit",
    "pool_timeout",
    "pgbouncer",
    "connect_timeout",
    "application_name",
    "allowPublicKeyRetrieval",
    "require_auth",
    "gssencmode",
    "channel_binding",
    "target_session_attrs",
    "currentSchema",
    "prepareThreshold",
    "reWriteBatchedInserts",
    "keepalives",
    "serverTimezone",
    "characterEncoding",
    "useUnicode",
    "charset",
    "socketTimeout",
    "sslsni",
    "sslcompression",
    "gsslib",
    "sslmode",
    "ssl",
    "sslcert",
    "sslkey",
    "sslrootcert",
    "sslcrl",
    "sslpassword",
    "ssl_ca",
    "sslaccept",
    "useSSL",
    "requireSSL",
    "verifyServerCertificate",
    "tls",
    "trustServerCertificate",
    "trustCertificateKeyStoreUrl",
    "clientCertificateKeyStoreUrl",
];

fn by_key<'a>(list: &[&'a str], key: &str) -> Option<&'a str> {
    list.iter().find(|name| option_key(name) == key).copied()
}

/// A control character (C0, DEL, C1), or a line or paragraph separator. Rust text holds no half of a surrogate pair.
fn is_control(c: char) -> bool {
    matches!(c, '\0'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{2028}' | '\u{2029}')
}

/// An option name: a letter, then letters, digits, "_", "." or "-". How many bytes of `text` it takes.
fn name_length(text: &str) -> usize {
    if !text.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return 0;
    }
    text.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
        .unwrap_or(text.len())
}

/// The name and the raw value of a `name=value` piece of a query.
fn option_piece(piece: &str) -> Option<(&str, &str)> {
    let (name, value) = piece.split_at(name_length(piece));
    let value = value.strip_prefix('=')?;
    if name.is_empty() || value.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
        return None;
    }
    Some((name, value))
}

struct Pieces<'a> {
    jdbc: bool,
    scheme: &'a str,
    login: Option<&'a str>,
    user: Option<&'a str>,
    password: Option<&'a str>,
    server: &'a str,
    path: &'a str,
    query: Option<&'a str>,
    tail: &'a str,
}

/// The scheme as written and what follows "://".
fn after_scheme(text: &str) -> Option<(&str, &str)> {
    if !text.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-')))
        .unwrap_or(text.len());
    let (scheme, rest) = text.split_at(end);
    Some((scheme, rest.strip_prefix("://")?))
}

/// The pieces of a string as text, nothing decoded, or `None` when it does not start with a scheme and "://". `jdbc`:
/// whether "jdbc:" stands in front, in any letter case; the authority runs to the first "/", "?" or "#"; the login is
/// the authority before its first "@", the user the login before its first ":", the password after it; the server is
/// the authority after that "@"; the path runs from the end of the authority to the first "?" or "#", and the query is
/// all after that "?"; `tail` is all after the authority.
fn cut(text: &str) -> Option<Pieces<'_>> {
    let jdbc_rest = match text.split_at_checked(5) {
        Some((head, rest)) if head.eq_ignore_ascii_case("jdbc:") => after_scheme(rest),
        _ => None,
    };
    let jdbc = jdbc_rest.is_some();
    let (scheme, rest) = jdbc_rest.or_else(|| after_scheme(text))?;
    let (authority, tail) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let (login, server) = match authority.split_once('@') {
        Some((login, server)) => (Some(login), server),
        None => (None, authority),
    };
    let (user, password) = match login.and_then(|l| l.split_once(':')) {
        Some((user, password)) => (Some(user), Some(password)),
        None => (login, None),
    };
    let (path, after) = tail.split_at(tail.find(['?', '#']).unwrap_or(tail.len()));
    Some(Pieces {
        jdbc,
        scheme,
        login,
        user,
        password,
        server,
        path,
        query: after.strip_prefix('?'),
        tail,
    })
}

/// Whether the text holds a connection string in a form that is left for later: key=value (psql, .NET, Azure for
/// redis), Go's tcp( or unix(, or JSON. Such a text has no "://".
pub fn later_form(text: &str) -> bool {
    if text.contains("://") {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    let go = ["tcp(", "unix("].iter().any(|word| {
        lower
            .match_indices(word)
            .any(|(at, _)| at == 0 || lower[..at].ends_with('@'))
    });
    js::trim_start(text).starts_with('{') || go || text.contains('=')
}

/// The scheme and the driver of the pieces, both in small letters, or `None` when they are not allowed.
fn scheme_of(pieces: &Pieces<'_>, strings: &Strings) -> Option<(String, String)> {
    if pieces.jdbc && !strings.jdbc {
        return None;
    }
    let lower = js::lower(pieces.scheme);
    let mut parts = lower.split('+');
    let (scheme, driver) = (parts.next()?, parts.next());
    if parts.next().is_some() || !strings.schemes.contains(&scheme) {
        return None;
    }
    if driver.is_some_and(|d| pieces.jdbc || !strings.drivers.contains(&d)) {
        return None;
    }
    Some((scheme.to_owned(), driver.unwrap_or_default().to_owned()))
}

/// The host, whether it is an IPv6 address (written in brackets, given without), and the port of the server part, or
/// `None` when it cannot be read: a port of 0 or above 65535, a bracket that holds no IPv6 address.
fn server_of(server: &str) -> Option<(String, bool, Option<u16>)> {
    let (host, ipv6, rest) = if let Some(bracketed) = server.strip_prefix('[') {
        let (inside, rest) = bracketed.split_once(']')?;
        Ipv6Addr::from_str(inside).ok()?;
        (inside, true, rest)
    } else {
        let end = server
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')))
            .unwrap_or(server.len());
        let (name, rest) = server.split_at(end);
        (name, false, rest)
    };
    let port = match rest {
        "" => None,
        _ => {
            let digits = rest.strip_prefix(':')?;
            if digits.is_empty() || digits.len() > 5 || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some(digits.parse::<u16>().ok().filter(|p| *p != 0)?)
        }
    };
    Some((host.to_owned(), ipv6, port))
}

/// The text percent-decoded as `decodeURIComponent` does it, or `None` where it throws.
pub(crate) fn try_decoded(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut run = Vec::new();
    let mut rest = text;
    loop {
        if let Some(after) = rest.strip_prefix('%') {
            let hex = after.get(..2).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))?;
            run.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &after[2..];
            continue;
        }
        // The bytes of one character are all escapes, so a run of them must be UTF-8 by itself.
        out.push_str(std::str::from_utf8(&run).ok()?);
        run.clear();
        let Some(next) = rest.chars().next() else {
            return Some(out);
        };
        out.push(next);
        rest = &rest[next.len_utf8()..];
    }
}

/// The text percent-decoded, or `None` when it holds a "%" that is no escape, bytes that are no UTF-8, or after
/// decoding a control character.
fn decoded(text: &str) -> Option<String> {
    try_decoded(text).filter(|value| !value.contains(is_control))
}

struct Written<'a> {
    name: &'a str,
    key: String,
    raw: &'a str,
    value: String,
}

/// The options of a query, or `None` when one cannot be read: a piece that is not a name written without escapes, then
/// "=", or a value that decoded cannot be read. Empty pieces are skipped.
fn options_of(query: Option<&str>) -> Option<Vec<Written<'_>>> {
    query
        .into_iter()
        .flat_map(|q| q.split('&'))
        .filter(|piece| !piece.is_empty())
        .map(|piece| {
            let (name, raw) = option_piece(piece)?;
            Some(Written {
                name,
                key: option_key(name),
                raw,
                value: decoded(raw)?,
            })
        })
        .collect()
}

/// One option of a read string: `name` as written, `key` as `option_key` gives it, `value` decoded.
#[derive(Clone, PartialEq, Eq)]
pub struct ConnectionOption {
    pub name: String,
    pub key: String,
    pub value: String,
}

/// What a connection string holds. `user`, `password` and `database` are '' when the string has none.
#[derive(Clone, PartialEq, Eq)]
pub struct ConnectionString {
    pub scheme: String,
    pub driver: String,
    pub jdbc: bool,
    pub host: String,
    pub ipv6: bool,
    pub port: Option<u16>,
    pub user: String,
    pub password: String,
    pub database: String,
    pub options: Vec<ConnectionOption>,
}

// A type that holds a secret, or a part of the string that may be one, prints `***` for it, so that no message of a
// failed assert or unwrap can show it.
impl fmt::Debug for ConnectionOption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // In a broken string a part of the password can stand where a name stands, so only a name of the fixed lists is
        // printed, as the list writes it.
        let name = by_key(KNOWN_OPTIONS, &self.key)
            .or_else(|| by_key(SERVER_OPTIONS, &self.key))
            .unwrap_or("***");
        write!(f, "ConnectionOption {{ name: {name}, value: *** }}")
    }
}

impl fmt::Debug for ConnectionString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectionString")
            .field("scheme", &self.scheme)
            .field("driver", &self.driver)
            .field("jdbc", &self.jdbc)
            .field("host", &self.host)
            .field("ipv6", &self.ipv6)
            .field("port", &self.port)
            .field("user", &format_args!("***"))
            .field("password", &format_args!("***"))
            .field("database", &self.database)
            .field("options", &self.options)
            .finish()
    }
}

/// A check of one written field; its error is the text of that field without the value, such as "user: must be ...".
pub type TextCheck<'a> = &'a dyn Fn(&str) -> Result<(), String>;

#[derive(Default, Clone, Copy)]
pub struct Checks<'a> {
    pub host: Option<TextCheck<'a>>,
    pub port: Option<&'a dyn Fn(u16) -> Result<(), String>>,
    pub user: Option<TextCheck<'a>>,
    pub database: Option<TextCheck<'a>>,
}

/// The text of the first part that fails its check; a ": " in front, from a check called with an empty place, is
/// dropped.
fn failed_check(read: &ConnectionString, check: &Checks<'_>) -> Option<String> {
    let text = |run: Option<TextCheck<'_>>, value: &str| match run {
        Some(run) if !value.is_empty() => run(value).err(),
        _ => None,
    };
    let message = text(check.host, &read.host)
        .or_else(|| check.port.zip(read.port).and_then(|(run, port)| run(port).err()))
        .or_else(|| text(check.user, &read.user))
        .or_else(|| text(check.database, &read.database))?;
    let message = message.strip_prefix(':').map_or(message.as_str(), js::trim_start);
    Some(format!(": {message}"))
}

/// Reads a connection string. Every part that the string holds is checked, also one that the entry overrides. The error
/// is a text of this file, see `describe`; it never holds a part of the string.
pub fn read_connection_string(text: &str, strings: &Strings, check: &Checks<'_>) -> Result<ConnectionString, String> {
    let fail = |error: &str| Err(error.to_owned());
    if text.is_empty() || text.len() > MAX_STRING_BYTES {
        return fail(CANNOT_READ);
    }
    if later_form(text) {
        return fail(LATER_FORM);
    }
    if text.contains(is_control) || js::trim(text) != text {
        return fail(CANNOT_READ);
    }
    let pieces = cut(text);
    let named = pieces.as_ref().and_then(|p| Some((p, scheme_of(p, strings)?)));
    let Some((pieces, (scheme, driver))) = named else {
        return Err(other_scheme(strings.schemes));
    };
    if text.contains('#') || pieces.server.contains('@') || pieces.tail.contains('@') {
        return fail(CANNOT_READ);
    }
    if pieces.server.contains(',') {
        return fail(SEVERAL_SERVERS);
    }
    if pieces.server.contains('%') {
        return fail(NO_SERVER);
    }
    let Some((host, ipv6, port)) = server_of(pieces.server) else {
        return fail(CANNOT_READ);
    };
    if host.is_empty() {
        return fail(NO_SERVER);
    }
    let user = decoded(pieces.user.unwrap_or_default());
    let password = decoded(pieces.password.unwrap_or_default());
    let database = decoded(pieces.path.get(1..).unwrap_or_default());
    let options = options_of(pieces.query);
    let (Some(user), Some(password), Some(database), Some(mut options)) = (user, password, database, options) else {
        return fail(CANNOT_READ);
    };
    // The login that a jdbc: string gives as options: user and password in exactly this spelling, at most once each,
    // with no raw "+" in their values. In any other string they stay options, and are refused below.
    let mut login = [None, None];
    let mut given = false;
    if pieces.jdbc {
        let is_login = |o: &Written<'_>| o.name == "user" || o.name == "password";
        for name in ["user", "password"] {
            if options.iter().filter(|o| o.name == name).count() > 1 {
                return fail(LOGIN_TWICE);
            }
        }
        if options.iter().any(|o| is_login(o) && o.raw.contains('+')) {
            return fail(CANNOT_READ);
        }
        for (place, name) in login.iter_mut().zip(["user", "password"]) {
            *place = options.iter().find(|o| o.name == name).map(|o| o.value.clone());
        }
        given = login.iter().any(Option::is_some);
        options.retain(|o| !is_login(o));
    }
    if let Some(refused) = options.iter().find_map(|o| by_key(SERVER_OPTIONS, &o.key)) {
        return Err(option_refused(refused));
    }
    if given && pieces.login.is_some() {
        return fail(LOGIN_TWICE);
    }
    let [login_user, login_password] = login;
    let read = ConnectionString {
        scheme,
        driver,
        jdbc: pieces.jdbc,
        host,
        ipv6,
        port,
        user: if given { login_user.unwrap_or_default() } else { user },
        password: if given {
            login_password.unwrap_or_default()
        } else {
            password
        },
        database,
        options: options
            .into_iter()
            .map(|o| ConnectionOption {
                name: o.name.to_owned(),
                key: o.key,
                value: o.value,
            })
            .collect(),
    };
    match failed_check(&read, check) {
        Some(failed) => Err(failed),
        None => Ok(read),
    }
}

/// Options of the jdbc drivers that name a key store or a trust store, how one is read, or how the TLS library is
/// chosen, by key: a set one is never read here (unknown).
const STORE_OPTIONS: &[&str] = &[
    "trustcertificatekeystoreurl",
    "trustcertificatekeystoretype",
    "trustcertificatekeystorepassword",
    "clientcertificatekeystoreurl",
    "clientcertificatekeystoretype",
    "clientcertificatekeystorepassword",
    "keystore",
    "keystoretype",
    "keystorepassword",
    "truststore",
    "truststoretype",
    "truststorepassword",
    "fallbacktosystemkeystore",
    "fallbacktosystemtruststore",
    "keymanagerfactoryprovider",
    "trustmanagerfactoryprovider",
    "fipscompliantjsse",
];

/// Options of libpq whose names hold ssl but that ask for no TLS, by key.
const NOT_TLS_OPTIONS: &[&str] = &["sslsni", "sslcompression", "gsslib"];

/// Whether an option is a TLS option. When in doubt a name counts: a TLS option that cannot be read is refused unless
/// the entry names tls.
pub fn is_tls_option(key: &str) -> bool {
    !NOT_TLS_OPTIONS.contains(&key)
        && (["ssl", "tls", "cert", "keystore", "truststore"]
            .iter()
            .any(|w| key.contains(w))
            || STORE_OPTIONS.contains(&key))
}

/// What a TLS option asks for, the weakest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Nothing,
    Require,
    Verify,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TlsAsked {
    pub level: Level,
    /// An option names a CA file.
    pub ca_file: bool,
    pub client_certificate: bool,
}

const NOTHING_VALUES: &[&str] = &[
    "disable",
    "disabled",
    "allow",
    "prefer",
    "preferred",
    "false",
    "0",
    "no",
    "off",
    "",
];
const YES_VALUES: &[&str] = &["true", "1", "yes", "on"];
const REQUIRE_VALUES: &[&str] = &["require", "required", "trust", "acceptinvalidcerts", "skipverify"];
const VERIFY_VALUES: &[&str] = &["verifyca", "verifyfull", "verifyidentity", "strict"];
const CA_FILE_OPTIONS: &[&str] = &[
    "sslrootcert",
    "sslca",
    "sslcafile",
    "sslcacert",
    "tlscafile",
    "tlscacert",
];
const CLIENT_OPTIONS: &[&str] = &[
    "sslcert",
    "sslkey",
    "sslpassword",
    "sslcertfile",
    "sslkeyfile",
    "tlscert",
    "tlskey",
    "tlscertfile",
    "tlskeyfile",
];

/// Whether an option names a CA file (sslrootcert, ssl_ca and the like), by its key.
pub fn is_ca_file_option(key: &str) -> bool {
    CA_FILE_OPTIONS.contains(&key)
}

/// What one TLS option asks for. `trusted`: the string is of the mariadb scheme and every trustServerCertificate in it
/// is set. The switches whose yes value is read as asking for a checked certificate are ssl and tls, and useSsl unless
/// trusted: drivers differ in what they do with them, and ksproxy takes the stricter reading in every string. A CA file
/// of exactly system is the system's CAs, any other a file. In a jdbc: string an empty value of a switch is not read as
/// nothing, since a jdbc driver may take an empty value as true; any other empty switch is unknown there.
fn option_asks(option: &ConnectionOption, read: &ConnectionString, trusted: bool) -> TlsAsked {
    let value = option_key(&option.value);
    let value = value.as_str();
    let asks = |level| TlsAsked {
        level,
        ca_file: false,
        client_certificate: false,
    };
    let key = option.key.as_str();
    let none = asks(Level::Nothing);
    if CA_FILE_OPTIONS.contains(&key) {
        if value.is_empty() {
            return none;
        }
        return TlsAsked {
            ca_file: option.value != "system",
            ..asks(Level::Verify)
        };
    }
    if CLIENT_OPTIONS.contains(&key) {
        if value.is_empty() {
            return none;
        }
        return TlsAsked {
            client_certificate: true,
            ..asks(Level::Unknown)
        };
    }
    if STORE_OPTIONS.contains(&key) {
        return if value.is_empty() { none } else { asks(Level::Unknown) };
    }
    let is_switch = matches!(key, "ssl" | "tls" | "usessl");
    if read.jdbc && value.is_empty() && !is_switch {
        return asks(Level::Unknown);
    }
    let yes = YES_VALUES.contains(&value) || (read.jdbc && value.is_empty());
    if yes && matches!(key, "ssl" | "tls") {
        return asks(Level::Verify);
    }
    if yes && key == "usessl" {
        return asks(if trusted { Level::Require } else { Level::Verify });
    }
    if NOTHING_VALUES.contains(&value) {
        return none;
    }
    if (key.contains("verify") || key.contains("check")) && (yes || matches!(value, "require" | "required")) {
        return asks(Level::Verify);
    }
    if YES_VALUES.contains(&value) || REQUIRE_VALUES.contains(&value) {
        return asks(Level::Require);
    }
    if VERIFY_VALUES.contains(&value) {
        return asks(Level::Verify);
    }
    asks(Level::Unknown)
}

/// Whether trustServerCertificate lowers useSsl to require: only in a string of the mariadb scheme, and only when the
/// option is there and every one of its values is true or 1 in exactly this spelling, so that a later false, or a value
/// that a driver may not read as true, is never passed over.
fn trusted_server(read: &ConnectionString) -> bool {
    let mut trust = read
        .options
        .iter()
        .filter(|o| o.key == "trustservercertificate")
        .peekable();
    read.scheme == "mariadb" && trust.peek().is_some() && trust.all(|o| o.value == "true" || o.value == "1")
}

/// What the TLS options of a read string ask for, the strongest of them. rediss:// asks for verify at least.
pub fn tls_asked(read: &ConnectionString) -> TlsAsked {
    let trusted = trusted_server(read);
    let start = TlsAsked {
        level: if read.scheme == "rediss" {
            Level::Verify
        } else {
            Level::Nothing
        },
        ca_file: false,
        client_certificate: false,
    };
    read.options
        .iter()
        .filter(|o| is_tls_option(&o.key))
        .map(|o| option_asks(o, read, trusted))
        .fold(start, |all, one| TlsAsked {
            level: all.level.max(one.level),
            ca_file: all.ca_file || one.ca_file,
            client_certificate: all.client_certificate || one.client_certificate,
        })
}

fn options_named<'a>(read: &'a ConnectionString, key: &'a str) -> impl Iterator<Item = &'a ConnectionOption> {
    read.options.iter().filter(move |o| o.key == key)
}

/// What channel_binding of a read string asks for: `Require`, `Nothing` (absent, prefer, disable, empty) or `Unknown`,
/// the strongest when it is there more than once.
pub fn channel_binding(read: &ConnectionString) -> Level {
    options_named(read, "channelbinding")
        .map(|o| match option_key(&o.value).as_str() {
            "require" => Level::Require,
            "prefer" | "disable" | "" => Level::Nothing,
            _ => Level::Unknown,
        })
        .max()
        .unwrap_or(Level::Nothing)
}

/// The methods that require_auth of libpq names, each of which may stand with a "!" in front.
const AUTH_METHODS: &[&str] = &["password", "md5", "gss", "sspi", "scram-sha-256", "none"];

#[derive(Clone, PartialEq, Eq)]
pub enum RequireAuth {
    Nothing,
    /// The value, decoded.
    Require(String),
    Unknown,
}

impl fmt::Debug for RequireAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RequireAuth::Nothing => "Nothing",
            RequireAuth::Require(_) => "Require(***)",
            RequireAuth::Unknown => "Unknown",
        })
    }
}

/// What require_auth of a read string asks for: nothing when it is absent or empty once; its methods when it is there
/// once and lists methods of `AUTH_METHODS` as written, comma-separated, each once, with a "!" in front of all of them
/// or of none; else unknown.
pub fn require_auth(read: &ConnectionString) -> RequireAuth {
    let given: Vec<&ConnectionOption> = options_named(read, "requireauth").collect();
    let value = match given.as_slice() {
        [] => return RequireAuth::Nothing,
        [only] if only.value.is_empty() => return RequireAuth::Nothing,
        [only] => &only.value,
        _ => return RequireAuth::Unknown,
    };
    let methods: Vec<&str> = value.split(',').collect();
    let mut seen = Vec::new();
    let mut negated = 0;
    for method in &methods {
        let name = method.strip_prefix('!').unwrap_or(method);
        negated += usize::from(method.starts_with('!'));
        if !AUTH_METHODS.contains(&name) || seen.contains(&name) {
            return RequireAuth::Unknown;
        }
        seen.push(name);
    }
    if negated != 0 && negated != methods.len() {
        return RequireAuth::Unknown;
    }
    RequireAuth::Require(value.clone())
}

/// Whether gssencmode of a read string is require, in any letter case and spelling, once or more.
pub fn gss_required(read: &ConnectionString) -> bool {
    options_named(read, "gssencmode").any(|o| option_key(&o.value) == "require")
}

/// The options that the kind uses by itself, so that the note does not name them.
#[derive(Debug, Default, Clone, Copy)]
pub struct Used {
    pub tls: bool,
    pub channel_binding: bool,
    pub require_auth: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unused {
    /// Names from the fixed list, once each, as the list writes them.
    pub known: Vec<&'static str>,
    /// How many other names, once each.
    pub others: usize,
}

pub fn unused_options(read: &ConnectionString, used: Used) -> Unused {
    let mut seen: Vec<&str> = Vec::new();
    let mut unused = Unused {
        known: Vec::new(),
        others: 0,
    };
    for key in read.options.iter().map(|o| o.key.as_str()) {
        if seen.contains(&key)
            || (used.tls && is_tls_option(key))
            || (used.channel_binding && key == "channelbinding")
            || (used.require_auth && key == "requireauth")
        {
            continue;
        }
        seen.push(key);
        match by_key(KNOWN_OPTIONS, key) {
            Some(name) => unused.known.push(name),
            None => unused.others += 1,
        }
    }
    unused
}

/// The note on unused options, to follow the name of the variable, or `None` when there are none.
pub fn unused_note(unused: &Unused) -> Option<String> {
    let Unused { known, others } = unused;
    if known.is_empty() {
        let noun = if *others == 1 { "option" } else { "options" };
        return (*others > 0).then(|| format!(": not used: {others} {noun}"));
    }
    let mut items: Vec<String> = known.iter().map(|&n| n.to_owned()).collect();
    if *others > 0 {
        items.push(format!("{others} more"));
    }
    Some(format!(": not used: {}", listed(&items, "and")))
}

/// How many bytes at the start of `text` are escapes, `%XX` one after the other.
fn escapes_length(text: &str) -> usize {
    text.as_bytes()
        .chunks_exact(3)
        .take_while(|c| c[0] == b'%' && c[1].is_ascii_hexdigit() && c[2].is_ascii_hexdigit())
        .count()
        * 3
}

/// The text percent-decoded as far as it can be: the whole, or else each run of escapes that decodes, or else each
/// escape of the run that decodes alone, the rest as written. Control characters are kept.
fn loose_decoded(text: &str) -> String {
    if let Some(whole) = try_decoded(text) {
        return whole;
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        let length = escapes_length(rest);
        if length == 0 {
            out.push(next);
            rest = &rest[next.len_utf8()..];
            continue;
        }
        let (run, after) = rest.split_at(length);
        match try_decoded(run) {
            Some(decoded) => out.push_str(&decoded),
            None => {
                for at in (0..run.len()).step_by(3) {
                    let escape = &run[at..at + 3];
                    out.push_str(&try_decoded(escape).unwrap_or_else(|| escape.to_owned()));
                }
            }
        }
        rest = after;
    }
    out
}

/// The least length of a guess, and of a piece of one, that `hidden_parts` adds beside the passwords of the string.
const LEAST_PIECE: usize = 3;
/// The most values that `option_secrets` takes, so that a long string full of options stays cheap.
const MOST_OPTION_GUESSES: usize = 16;

fn piece_end(c: char) -> bool {
    matches!(c, '?' | '&' | ';' | '#' | ',') || js::is_space(c)
}

/// The text after the first ":" up to the first raw "@" after it, and up to the last raw "@", after the scheme: the
/// password, also when a raw "@", "/", "?" or "#" broke the string.
fn login_guesses(text: &str) -> Vec<&str> {
    let rest = text.split_once("://").map_or(text, |(_, rest)| rest);
    let Some((_, after)) = rest.split_once(':') else {
        return Vec::new();
    };
    let (Some(first), Some(last)) = (after.find('@'), after.rfind('@')) else {
        return Vec::new();
    };
    vec![&after[..first], &after[..last]]
}

/// Where the next `&name=` starts.
fn next_option(text: &str) -> Option<usize> {
    text.match_indices('&').map(|(at, _)| at).find(|&at| {
        let after = &text[at + 1..];
        let name = name_length(after);
        name > 0 && after[name..].starts_with('=')
    })
}

/// The values of the name=value pieces whose name, decoded as far as it can be and compared as `option_key` compares,
/// holds pass, pwd, secret or token. A name stands at the start or after ? & ; # , or a space. Each gives two values:
/// up to the next of these signs, and up to the next &name= or the end, for a password with a raw "&".
fn option_secrets(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    // The signs that end a name. `before` is the sign in front of it: behind a "=" stands a value, not a name.
    let stops = |c: char| piece_end(c) || c == '=';
    let mut before = None;
    let mut at = 0;
    while found.len() < MOST_OPTION_GUESSES {
        let end = text[at..].find(stops).map_or(text.len(), |length| at + length);
        let Some(stop) = text[end..].chars().next() else {
            break;
        };
        if end > at && stop == '=' && before.is_none_or(piece_end) {
            let name = option_key(&loose_decoded(&text[at..end]));
            if ["pass", "pwd", "secret", "token"].iter().any(|w| name.contains(w)) {
                let rest = &text[end + 1..];
                found.push(&rest[..rest.find(piece_end).unwrap_or(rest.len())]);
                found.push(&rest[..next_option(rest).unwrap_or(rest.len())]);
            }
        }
        before = Some(stop);
        at = end + stop.len_utf8();
    }
    found
}

/// The values of the password options of a jdbc: query as the reader reads them, written as they are.
fn jdbc_passwords(query: Option<&str>) -> impl Iterator<Item = &str> {
    query
        .into_iter()
        .flat_map(|q| q.split('&'))
        .filter_map(|piece| piece.strip_prefix("password="))
}

/// Options that hold a secret beside the password, by key. None is used, and none is a guess: in a string that the
/// reader accepts, its value is hidden at any length, as the password is.
const SECRET_OPTIONS: &[&str] = &[
    "sslpassword",
    "trustcertificatekeystorepassword",
    "clientcertificatekeystorepassword",
    "keystorepassword",
    "truststorepassword",
    "password1",
    "password2",
    "password3",
];

/// The values of the options of a query whose key is one of `SECRET_OPTIONS`, written as they are; a value with a raw
/// "+" also with each "+" as "%20", since some drivers read "+" in a query as a space.
fn secret_options(query: Option<&str>) -> Vec<String> {
    let mut values = Vec::new();
    for piece in query.into_iter().flat_map(|q| q.split('&')) {
        let Some((name, value)) = option_piece(piece) else {
            continue;
        };
        if SECRET_OPTIONS.contains(&option_key(name).as_str()) {
            values.push(value.to_owned());
            if value.contains('+') {
                values.push(value.replace('+', "%20"));
            }
        }
    }
    values
}

/// Every scheme and driver of the three kinds, with "jdbc:": a string that the reader takes so is one whose password is
/// only where the reader reads it.
const ANY_STRINGS: Strings = Strings {
    schemes: &[
        "postgres",
        "postgresql",
        "mysql",
        "mariadb",
        "mysql2",
        "redis",
        "rediss",
    ],
    drivers: &[
        "psycopg",
        "psycopg2",
        "asyncpg",
        "pg8000",
        "pymysql",
        "mysqldb",
        "mysqlconnector",
        "aiomysql",
        "asyncmy",
    ],
    jdbc: true,
};

/// Keeps the first of each value, in order.
fn unique(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    values.into_iter().filter(|v| seen.insert(v.clone())).collect()
}

/// Every text that must be hidden for a connection string, also a broken one. A text of more than `MAX_STRING_BYTES`,
/// which the reader refuses, gives only itself and its printed forms. Else: the passwords the string gives, and in a
/// string that the reader accepts the values of `SECRET_OPTIONS`, as written and decoded, at any length; the guesses,
/// as written and decoded; the part after a ";" of each of these; the pieces of each raw one between raw "@", "/", "?"
/// and "#"; guesses and parts only of `LEAST_PIECE` characters or more; then the whole string; then the printed forms
/// of each.
pub fn hidden_parts(text: &str, printed_forms: impl Fn(&str) -> Vec<String>) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    if text.len() > MAX_STRING_BYTES {
        return unique(std::iter::once(text.to_owned()).chain(printed_forms(text)));
    }
    let pieces = cut(text);
    let accepted = read_connection_string(text, &ANY_STRINGS, &Checks::default()).is_ok();
    let mut sure: Vec<String> = Vec::new();
    if let Some(pieces) = &pieces {
        sure.extend(pieces.password.map(str::to_owned));
        if pieces.jdbc {
            sure.extend(jdbc_passwords(pieces.query).map(str::to_owned));
        }
        if accepted {
            sure.extend(secret_options(pieces.query));
        }
    }
    // In a string that the reader takes, the password is only where it reads it, and an option such as
    // passwordCharacterEncoding=UTF-8 would hide UTF-8 everywhere.
    let mut guesses = login_guesses(text);
    if !accepted {
        guesses.extend(option_secrets(text));
    }
    let both = |value: &str| [value.to_owned(), loose_decoded(value)];
    let sure_values: Vec<String> = sure.iter().flat_map(|v| both(v)).collect();
    let guess_values: Vec<String> = guesses.iter().flat_map(|v| both(v)).collect();
    // The part after the first ";" (Neon's endpoint=...;password).
    let after_semicolon = sure_values
        .iter()
        .chain(&guess_values)
        .filter_map(|v| v.split_once(';').map(|(_, rest)| rest.to_owned()));
    let broken = sure
        .iter()
        .map(String::as_str)
        .chain(guesses.iter().copied())
        .filter(|v| v.contains(['@', '/', '?', '#']))
        .flat_map(|v| v.split(['@', '/', '?', '#']).map(str::to_owned));
    let derived: Vec<String> = after_semicolon.chain(broken).collect();
    let long = guess_values
        .iter()
        .chain(&derived)
        .filter(|v| js::len(v) >= LEAST_PIECE);
    let all = unique(
        sure_values
            .iter()
            .chain(long)
            .cloned()
            .chain([text.to_owned()])
            .filter(|v| !v.is_empty()),
    );
    let forms: Vec<String> = all.iter().flat_map(|v| printed_forms(v)).collect();
    unique(all.into_iter().chain(forms))
}

/// The printed forms that `hidden_parts` takes when a kind has none of its own.
pub fn json_printed(value: &str) -> Vec<String> {
    shared::json_forms(&[value])
}

#[cfg(test)]
mod tests;
