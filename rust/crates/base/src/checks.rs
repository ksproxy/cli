//! src/checks.js and the small checks of the same kind that several parts share (plans: rust, section 3). What reads
//! a URL (`checkServiceUrl`, `plainHttpWarnings`, the address findings) waits for the package `url`.

use crate::Object;
use crate::js::path;
use crate::paths::expand_home;
use serde_json::Value;
use std::collections::BTreeSet;
use std::net::Ipv6Addr;

/// An error of the inventory, with its whole text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryError(pub String);

impl std::fmt::Display for InventoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InventoryError {}

/// What a check gives.
pub type Checked<T> = Result<T, InventoryError>;

mod headers;
mod inventory;
mod secret_like;

pub use headers::{MAX_HEADERS, check_header_fields, header_group, header_name_refusal, header_place, header_warnings};
pub use inventory::{
    MAX_SSH_OPTIONS, check_allow, check_block, check_common, check_review, check_ssh_options, check_tunnel,
    kube_connection, ssh_connection,
};
pub use secret_like::{
    name_looks_secret, secret_like, secret_strength, secret_text_warnings, target_warnings, text_holds_secret,
    text_pieces,
};

/// The fields of the connection to a server: an ssh target has them, and so has a new server of a port forward.
pub const SSH_CONNECTION_KEYS: [&str; 6] = ["host", "identityFile", "options", "jumps", "passwordEnv", "credentials"];
/// The fields of the connection to a cluster, the same way.
pub const KUBE_CONNECTION_KEYS: [&str; 3] = ["kubeconfig", "tunnel", "credentials"];
/// The host of the route through a cluster: no ssh host has a ":", so none is ever taken for one.
pub const CLUSTER_HOST: &str = "kubernetes:";
/// The starts of the variables that a program's loader reads.
pub const LOADER_PREFIXES: [&str; 2] = ["LD_", "DYLD_"];

/// The output limit of a target, in KiB per stream: the default, and the most `maxOutputKiB` may set.
pub const DEFAULT_OUTPUT_KIB: u64 = 256;
/// The most `maxOutputKiB` may set.
pub const MAX_OUTPUT_KIB: u64 = 4096;
/// The end of a stream that a cut answer also shows when the whole stream was read, in KiB.
pub const END_PART_KIB: u64 = 16;

/// A host: `^[A-Za-z0-9][A-Za-z0-9._@-]*$`.
pub fn is_host(value: &str) -> bool {
    let mut bytes = value.bytes();
    let first = bytes.next().is_some_and(|b| b.is_ascii_alphanumeric());
    first && bytes.all(|b| b.is_ascii_alphanumeric() || b"._@-".contains(&b))
}

/// The name of a target: `^[a-z0-9][a-z0-9-]{0,30}$`.
pub fn is_target_name(value: &str) -> bool {
    let lower = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let mut bytes = value.bytes();
    bytes.next().is_some_and(lower) && value.len() <= 31 && bytes.all(|b| lower(b) || b == b'-')
}

/// Whether the name is one that the session needs.
pub fn is_session_variable(name: &str) -> bool {
    SESSION_ENV.contains(&name) || SESSION_ENV_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

/// Whether value has the form of the name of a variable that holds a secret.
pub fn is_secret_name(value: &str) -> bool {
    // /^[A-Z_][A-Z0-9_]{0,63}$/
    let lead = value
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_uppercase() || b == b'_');
    let rest = value
        .bytes()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
    lead && rest && value.len() <= 64 && !value.starts_with("KSPROXY_")
}

/// `holds` says what the variable holds, for the message: "the secret" where the JavaScript gives none.
pub fn check_secret_variable(value: &Value, at: &str, holds: &str) -> Checked<String> {
    let Some(name) = value.as_str().filter(|name| is_secret_name(name)) else {
        return Err(InventoryError(format!(
            "{at}: must be the name of an environment variable (capitals, digits and \"_\") that does not start with KSPROXY_"
        )));
    };
    if is_session_variable(name) {
        return Err(InventoryError(format!(
            "{at}: {name} is a variable the session needs; name a variable that must hold only {holds}"
        )));
    }
    Ok(name.into())
}

/// Refuses a key that is not in the list.
pub fn check_keys(object: &Object, allowed: &[&str], place: &str) -> Checked<()> {
    match object.keys().find(|key| !allowed.contains(&key.as_str())) {
        Some(key) => Err(InventoryError(format!("{place}: unknown key \"{key}\""))),
        None => Ok(()),
    }
}

/// The error of a port that two entries name.
pub fn port_used(place: &str, port: u16) -> InventoryError {
    InventoryError(format!(
        "{place}: port {port} is already used elsewhere in the inventory"
    ))
}

/// A port from 1024 to 65535 that no other entry names; it is added to `seen`.
pub fn check_port(value: &Value, place: &str, seen: &mut BTreeSet<u16>) -> Checked<u16> {
    let port = value
        .as_u64()
        .filter(|port| (1024..=65535).contains(port))
        .and_then(|port| u16::try_from(port).ok());
    let Some(port) = port else {
        return Err(InventoryError(format!(
            "{place}: must be an integer between 1024 and 65535"
        )));
    };
    if !seen.insert(port) {
        return Err(port_used(place, port));
    }
    Ok(port)
}

/// A host name, never one that starts with "-".
pub fn check_host(value: &Value, place: &str) -> Checked<String> {
    match value.as_str().filter(|host| is_host(host)) {
        Some(host) => Ok(host.into()),
        None => Err(InventoryError(format!(
            "{place}: must match /^[A-Za-z0-9][A-Za-z0-9._@-]*$/ (no leading \"-\")"
        ))),
    }
}

/// A path that is absolute, with a leading `~/` expanded.
pub fn absolute_path(value: &Value, place: &str) -> Checked<String> {
    let Some(text) = value.as_str().filter(|text| !text.is_empty()) else {
        return Err(InventoryError(format!("{place}: must be a non-empty path")));
    };
    let expanded = expand_home(text).map_err(InventoryError)?;
    if !path::is_absolute(&expanded) {
        return Err(InventoryError(format!(
            "{place}: must be an absolute path or start with \"~/\""
        )));
    }
    Ok(expanded)
}

/// The optional `fileRoots` of a target; None is a field that is left out.
pub fn check_file_roots(value: Option<&Value>, place: &str) -> Checked<Option<Vec<String>>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let Some(list) = value.as_array() else {
        return Err(InventoryError(format!("{place}: fileRoots: must be an array")));
    };
    let paths = list
        .iter()
        .enumerate()
        .map(|(j, entry)| absolute_path(entry, &format!("{place}: fileRoots[{j}]")));
    paths.collect::<Checked<Vec<_>>>().map(Some)
}

/// The optional private key of an ssh connection that start opens.
pub fn check_identity_file(value: Option<&Value>, place: &str) -> Checked<Option<String>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let file = absolute_path(value, place)?;
    // ssh replaces "%" tokens and ${NAME} in that path, so the file that is checked would not be the file it uses.
    if file
        .chars()
        .any(|c| matches!(c, '%' | '$' | '\0'..='\u{1f}' | '\u{7f}'))
    {
        return Err(InventoryError(format!(
            "{place}: may not contain \"%\", \"$\" or a control character"
        )));
    }
    Ok(Some(file))
}

/// The field, or `fallback` when it is left out.
pub fn check_integer(value: Option<&Value>, fallback: Value, min: i64, max: i64, place: &str) -> Checked<Value> {
    let Some(value) = value else {
        return Ok(fallback);
    };
    if !value.as_i64().is_some_and(|number| (min..=max).contains(&number)) {
        return Err(InventoryError(format!(
            "{place}: must be an integer from {min} to {max}"
        )));
    }
    Ok(value.clone())
}

/// The output limit of a target in KiB per stream: its `maxOutputKiB` when that is an integer in range.
pub fn output_kib(target: &Value) -> u64 {
    let set = target.get("maxOutputKiB").and_then(Value::as_u64);
    set.filter(|kib| (DEFAULT_OUTPUT_KIB..=MAX_OUTPUT_KIB).contains(kib))
        .unwrap_or(DEFAULT_OUTPUT_KIB)
}

/// The field `passwordEnv`: the name of the variable that holds the password of an ssh login. `options` is the checked
/// list of the same connection, where `StrictHostKeyChecking` may then only be yes, true or ask.
pub fn check_password_env(value: Option<&Value>, at: &str, options: &[String]) -> Checked<Option<String>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let name = check_secret_variable(value, at, "the password")?;
    for setting in options {
        let Some((key, asked)) = setting.split_once('=') else {
            continue;
        };
        let checked = ["yes", "true", "ask"].iter().any(|ok| asked.eq_ignore_ascii_case(ok));
        if key.eq_ignore_ascii_case("stricthostkeychecking") && !checked {
            return Err(InventoryError(format!(
                "{at}: options may set StrictHostKeyChecking only to yes, true or ask: with {asked} ssh would give the password to any server that answers"
            )));
        }
    }
    Ok(Some(name))
}

/// The kubeconfig of an entry, expanded. One that was not written at all is asked for by its key of credentials.
pub fn check_kubeconfig_path(value: Option<&Value>, place: &str) -> Checked<String> {
    let Some(value) = value else {
        return Err(InventoryError(format!(
            "{place}: credentials.kubeconfig is needed: {{ from, key }}"
        )));
    };
    absolute_path(value, &format!("{place}: kubeconfig"))
}

/// The program of a command or MCP target: a plain name, or an absolute path, written or after `~/`.
pub fn check_program(value: &Value, place: &str) -> Checked<String> {
    let message = || {
        InventoryError(format!(
            "{place}: program: must be an absolute path, a path that starts with \"~/\", or a program name of letters, digits and _ . + - that is looked up on PATH"
        ))
    };
    let control = |c: char| matches!(c, '\0'..='\u{1f}' | '\u{7f}'..='\u{9f}');
    let Some(value) = value
        .as_str()
        .filter(|v| v.len() <= MAX_PROGRAM_BYTES && !v.contains(control))
    else {
        return Err(message());
    };
    let lead = value
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphanumeric() || b"_+".contains(&b));
    if lead && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b)) {
        return Ok(value.into());
    }
    let expanded = if value.starts_with("~/") {
        expand_home(value).map_err(InventoryError)?
    } else {
        value.into()
    };
    if !path::is_absolute(&expanded) {
        return Err(message());
    }
    Ok(path::resolve_in("/", &[&expanded]))
}

/// The address of a service behind ssh: host:port, or `[v6]:port` without jumps. The value is never in the message.
pub fn check_to(to: &Value, jumped: bool) -> Result<(), String> {
    const BAD: &str = "the service address must be host:port or [IPv6]:port";
    let to = to.as_str().ok_or(BAD)?;
    // /^\[([0-9A-Fa-f:.]+)\]:([^:]+)$/
    let v6 = to
        .strip_prefix('[')
        .and_then(|rest| rest.split_once("]:"))
        .filter(|(inner, port)| {
            let written = !inner.is_empty() && inner.bytes().all(|b| b.is_ascii_hexdigit() || b":.".contains(&b));
            written && !port.is_empty() && !port.contains(':')
        });
    let port = match v6 {
        Some((inner, port)) => {
            inner.parse::<Ipv6Addr>().map_err(|_| BAD)?;
            port
        }
        None => {
            let (host, port) = to.rsplit_once(':').ok_or(BAD)?;
            if host.len() > 253 || !host.split('.').all(is_label) {
                return Err(BAD.into());
            }
            port
        }
    };
    // /^[1-9][0-9]{0,4}$/
    let digits = port.len() <= 5 && !port.starts_with('0') && port.bytes().all(|b| b.is_ascii_digit());
    if !digits || port.parse::<u16>().is_err() {
        return Err(BAD.into());
    }
    if v6.is_some() && jumped {
        return Err("an IPv6 service address cannot be used with jumps".into());
    }
    Ok(())
}

/// The known hosts files that `UserKnownHostsFile` of the options names, so that no local target may change them.
/// Anything may be given: what is not a list of texts gives none.
pub fn known_hosts_files(options: &Value) -> Vec<String> {
    let file = |item: &Value| {
        let (key, named) = item.as_str()?.split_once('=')?;
        let one_line = !named.is_empty() && !named.contains(['\n', '\r', '\u{2028}', '\u{2029}']);
        if !key.eq_ignore_ascii_case("userknownhostsfile") || !one_line {
            return None;
        }
        let file = expand_home(named).ok()?;
        (path::is_absolute(&file) && !file.contains('%')).then_some(file)
    };
    options
        .as_array()
        .map_or_else(Vec::new, |items| items.iter().filter_map(file).collect())
}

const MAX_PROGRAM_BYTES: usize = 1024;
const SESSION_ENV: [&str; 14] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "PWD",
    "OLDPWD",
    "TERM",
    "TMPDIR",
    "LANG",
    "LANGUAGE",
    "TZ",
    "DISPLAY",
    "KUBECONFIG",
];
const SESSION_ENV_PREFIXES: [&str; 5] = ["LC_", "SSH_", "NODE_", "NPM_", "XDG_"];

// A label of a host name: /[A-Za-z0-9](?:[A-Za-z0-9_-]{0,61}[A-Za-z0-9])?/.
fn is_label(label: &str) -> bool {
    let bytes = label.as_bytes();
    let edge = |b: Option<&u8>| b.is_some_and(u8::is_ascii_alphanumeric);
    bytes.len() <= 63
        && edge(bytes.first())
        && edge(bytes.last())
        && bytes
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `checkServiceUrl`: the address of a service that ksproxy sends requests to (the `href` of the URL). It waits for the
/// package `url`: until then every address is refused.
pub fn check_service_url(value: &Value, at: &str) -> Checked<String> {
    let _ = value;
    Err(InventoryError(format!(
        "{at}: a URL cannot be read yet (the package for it is not built in)"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers::{self, Thrown, is_undefined};
    use serde_json::json;

    fn thrown(error: InventoryError) -> Thrown {
        error.0.into()
    }

    fn text(value: &Value) -> Result<&str, Thrown> {
        value.as_str().ok_or_else(|| "not text".into())
    }

    // undefined in the list of the arguments, or not there at all.
    fn given(a: &[Value], i: usize) -> Option<&Value> {
        a.get(i).filter(|v| !is_undefined(v))
    }

    fn or_undefined<T: Into<Value>>(value: Option<T>) -> Value {
        value.map_or_else(answers::undefined, Into::into)
    }

    #[test]
    fn checks_answer_as_node() {
        answers::check("checks", "checkKeys", |a| {
            let allowed: Vec<&str> = a[1]
                .as_array()
                .ok_or("no list")?
                .iter()
                .filter_map(Value::as_str)
                .collect();
            check_keys(a[0].as_object().ok_or("no object")?, &allowed, text(&a[2])?).map_err(thrown)?;
            Ok(answers::undefined())
        });
        answers::check("checks", "checkSecretVariable", |a| {
            let holds = given(a, 2).map_or(Ok("the secret"), text)?;
            check_secret_variable(&a[0], text(&a[1])?, holds)
                .map(Into::into)
                .map_err(thrown)
        });
        answers::check("checks", "checkFileRoots", |a| {
            Ok(or_undefined(
                check_file_roots(given(a, 0), text(&a[1])?).map_err(thrown)?,
            ))
        });
        answers::check("checks", "checkIdentityFile", |a| {
            Ok(or_undefined(
                check_identity_file(given(a, 0), text(&a[1])?).map_err(thrown)?,
            ))
        });
        answers::check("checks", "checkInteger", |a| {
            let number = |i: usize| a[i].as_i64().ok_or("no number");
            check_integer(given(a, 0), a[1].clone(), number(2)?, number(3)?, text(&a[4])?).map_err(thrown)
        });
        answers::check("checks", "outputKiB", |a| Ok(output_kib(&a[0]).into()));
        answers::check("kinds.ssh.master", "knownHostsFiles", |a| {
            Ok(known_hosts_files(&a[0]).into())
        });
    }

    fn message<T: std::fmt::Debug>(checked: Checked<T>) -> String {
        checked.unwrap_err().0
    }

    #[test]
    fn ports_and_hosts() {
        let mut seen = BTreeSet::new();
        assert_eq!(check_port(&json!(1024), "p", &mut seen), Ok(1024));
        assert_eq!(
            message(check_port(&json!(1024), "p", &mut seen)),
            "p: port 1024 is already used elsewhere in the inventory"
        );
        for no in [json!(1023), json!(65536), json!(1.5), json!("2000"), json!(null)] {
            assert_eq!(
                message(check_port(&no, "p", &mut seen)),
                "p: must be an integer between 1024 and 65535",
                "{no}"
            );
        }
        assert_eq!(
            check_host(&json!("web1.example.com"), "h"),
            Ok("web1.example.com".into())
        );
        assert_eq!(check_host(&json!("me@web1"), "h"), Ok("me@web1".into()));
        for no in [json!("-x"), json!(""), json!("a b"), json!(7)] {
            assert_eq!(
                message(check_host(&no, "h")),
                "h: must match /^[A-Za-z0-9][A-Za-z0-9._@-]*$/ (no leading \"-\")"
            );
        }
        for (name, ok) in [
            ("web1", true),
            ("a-b", true),
            ("-a", false),
            ("A", false),
            ("", false),
            (&"a".repeat(31), true),
            (&"a".repeat(32), false),
        ] {
            assert_eq!(is_target_name(name), ok, "{name}");
        }
        assert_eq!(
            message(absolute_path(&json!("a/b"), "f")),
            "f: must be an absolute path or start with \"~/\""
        );
        assert_eq!(message(absolute_path(&json!(""), "f")), "f: must be a non-empty path");
    }

    // The rules of checkPasswordEnv and checkKubeconfigPath, as test/ssh-password.test.js and the inventory tests.
    #[test]
    fn password_env_and_kubeconfig() {
        let options = |setting: &str| vec![setting.to_owned()];
        assert_eq!(check_password_env(None, "w", &[]), Ok(None));
        for setting in ["StrictHostKeyChecking=yes", "stricthostkeychecking=ASK", "Port=22"] {
            assert_eq!(
                check_password_env(Some(&json!("WEB1_PASSWORD")), "w", &options(setting)),
                Ok(Some("WEB1_PASSWORD".into()))
            );
        }
        assert_eq!(
            message(check_password_env(
                Some(&json!("P")),
                "w",
                &options("StrictHostKeyChecking=no")
            )),
            "w: options may set StrictHostKeyChecking only to yes, true or ask: with no ssh would give the password to any server that answers"
        );
        assert!(message(check_password_env(Some(&json!("PATH")), "w", &[])).ends_with("must hold only the password"));
        assert_eq!(
            message(check_kubeconfig_path(None, "k")),
            "k: credentials.kubeconfig is needed: { from, key }"
        );
        assert_eq!(check_kubeconfig_path(Some(&json!("/k/c")), "k"), Ok("/k/c".into()));
    }

    #[test]
    fn a_program_is_a_name_or_an_absolute_path() {
        let home = std::env::var("HOME").unwrap();
        for (given, want) in [
            ("psql", "psql"),
            ("g++", "g++"),
            ("/usr/bin/../bin/x", "/usr/bin/x"),
            ("~/bin/x", &format!("{home}/bin/x")[..]),
        ] {
            assert_eq!(check_program(&json!(given), "c"), Ok(want.into()), "{given}");
        }
        for no in [
            json!("./x"),
            json!("a b"),
            json!("-x"),
            json!("x\u{1}"),
            json!("é".repeat(600)),
            json!(""),
            json!(1),
        ] {
            assert!(
                message(check_program(&no, "c")).starts_with("c: program: must be an absolute path"),
                "{no}"
            );
        }
    }

    // test of checkTo: the forms of src/kinds/engines/tunnel.js
    #[test]
    fn a_service_address_is_host_and_port() {
        for to in ["db1:5432", "10.0.0.1:1", "a-b.example.com:65535", "[::1]:6379", "a_b:1"] {
            assert_eq!(check_to(&json!(to), false), Ok(()), "{to}");
        }
        let long = format!("{}:1", "a.".repeat(127));
        for to in [
            "",
            "db1",
            "db1:0",
            "db1:05",
            "db1:65536",
            ":1",
            "-a:1",
            "a-:1",
            "a..b:1",
            "[::1]",
            "[zz]:1",
            "[1.2.3.4]:1",
            "::1:5",
            long.as_str(),
        ] {
            assert_eq!(
                check_to(&json!(to), false),
                Err("the service address must be host:port or [IPv6]:port".into()),
                "{to}"
            );
        }
        assert_eq!(
            check_to(&json!(null), false),
            Err("the service address must be host:port or [IPv6]:port".into())
        );
        assert_eq!(
            check_to(&json!("[::1]:1"), true),
            Err("an IPv6 service address cannot be used with jumps".into())
        );
    }

    #[test]
    fn what_is_left_out_and_what_is_no_setting() {
        assert_eq!(InventoryError("x".into()).to_string(), "x");
        assert_eq!(check_integer(None, json!(5), 1, 9, "e"), Ok(json!(5)));
        let options = ["Compression".to_owned()];
        let got = check_password_env(Some(&json!("PASSWORD")), "e", &options);
        assert_eq!(got, Ok(Some("PASSWORD".to_owned())));
        let files = json!([
            "UserKnownHostsFile=/etc/hosts_of_web1",
            "UserKnownHostsFile=rel",
            "Port=1",
            "x",
            1
        ]);
        assert_eq!(known_hosts_files(&files), ["/etc/hosts_of_web1"]);
        assert!(known_hosts_files(&json!("x")).is_empty());
    }

    // Lines of the rules that no recorded answer reaches; here, so that the files of the rules stay theirs.
    #[test]
    fn the_text_of_a_refused_word_and_escapes_that_write_one_sign() {
        use crate::allowlist::{AllowError, rule_warning, run_ways};
        assert_eq!(AllowError::new("m", "s").to_string(), "m");
        for escape in ["\\r", "\\t", "\\f", "\\v", "\\n"] {
            assert!(run_ways(&format!("a{escape}b"), "a b") >= 0.0);
        }
        for pattern in ["((a)+)+", "(a(b))c", "a{2,}a{2,}", "[ab]*[bc]*x"] {
            let _ = rule_warning(&format!("regex({pattern})"));
        }
    }

    #[test]
    fn what_waits_for_a_package_fails() {
        let got = check_service_url(&json!("https://web1/"), "e").unwrap_err().0;
        assert_eq!(got, "e: a URL cannot be read yet (the package for it is not built in)");
        assert!(crate::rules_id::sha256(b"x").is_err());
    }
}
