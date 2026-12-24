//! What the client prints, and the question that open asks the server.

use ksp_base::{Object, js};
use serde_json::Value;

/// The reason of a SKIPPED line and the way out, a line of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub error: String,
    pub way_out: String,
}

/// What open learned from the question at open.
#[derive(Debug, Default)]
pub struct ServerAsked {
    pub failure: Option<Failure>,
    pub server: Option<&'static str>,
    /// A connection pooler refused the startup options.
    pub no_startup_options: bool,
}

fn has(text: &str, part: &str) -> bool {
    js::lower(text).contains(part)
}

/// The text in lower case without the names of the target that hold the word certificate and are longer than it, the
/// longest first: a host such as certificate-db.internal must not look like a word of the client.
fn without_names(text: &str, target: &Object, database_key: &str) -> String {
    let mut names: Vec<&str> = ["host", "user", database_key]
        .iter()
        .filter_map(|key| target.get(*key).and_then(Value::as_str))
        .filter(|name| has(name, "certificate") && js::len(name) > "certificate".len())
        .collect();
    names.sort_by_key(|name| std::cmp::Reverse(js::len(name)));
    names
        .iter()
        .fold(js::lower(text), |rest, name| rest.replace(&js::lower(name), ""))
}

/// The host a certificate was checked against, in a way out: never its name.
fn checked_host(target: &Object, forward: Option<&str>) -> String {
    if let Some(uri_env) = target.get("uriEnv") {
        return format!("the host in {}", js::to_text(uri_env));
    }
    match forward {
        None => "the \"host\" of this target".to_owned(),
        Some(forward) => format!("the host in \"to\" of portforward {forward}"),
    }
}

/// `"a"`, `"a" or "b"`, `"a", "b" or "c"`.
pub(super) fn one_of(words: &[&str]) -> String {
    let quoted: Vec<String> = words.iter().map(|word| format!("\"{word}\"")).collect();
    match quoted.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => quoted.concat(),
    }
}

/// The way out of a certificate that did not verify, by what it was checked against. It names a way to skip the check
/// only with the modes, of those of the kind, that check no certificate.
fn certificate_way_out(target: &Object, ca_bundle: Option<&str>, forward: Option<&str>, modes: &[&str]) -> String {
    let host = checked_host(target, forward);
    let skipping: Vec<&str> = ["require", "prefer"]
        .into_iter()
        .filter(|mode| modes.contains(mode))
        .collect();
    let skip = (!skipping.is_empty()).then(|| format!("set \"tls\" to {} to skip the check", one_of(&skipping)));
    if target.get("caFile") != Some(&Value::Null) {
        return format!(
            "the certificate was checked against the CA in \"caFile\" and {host}; check that \"caFile\" names the CA that signed it, and that the certificate names this host"
        );
    }
    if ca_bundle.is_some() {
        let ways = skip.map_or_else(
            || "or name it in \"caFile\"".to_owned(),
            |skip| format!("name it in \"caFile\", or {skip}"),
        );
        return format!(
            "the certificate was checked against the system's CAs, those of NODE_EXTRA_CA_CERTS, the extra CAs and {host}; check that \"extraCaFiles\" or --extra-ca-file names the CA that signed it, {ways}"
        );
    }
    let skip = skip.map_or_else(String::new, |skip| format!(", or {skip}"));
    format!(
        "the certificate was checked against the system's CAs and {host}; name the CA that signed it in \"caFile\"{skip}"
    )
}

/// The failure of a server that offers no TLS.
pub(super) fn no_tls_failure(target: &Object, modes: &[&str]) -> Failure {
    let tls = target.get("tls").map_or_else(|| "undefined".to_owned(), js::to_text);
    let without = if modes.contains(&"prefer") {
        "; set \"tls\" to \"prefer\" to connect without it"
    } else {
        ""
    };
    Failure {
        error: "the server does not offer TLS".to_owned(),
        way_out: format!("\"tls\" is \"{tls}\", which needs TLS{without}"),
    }
}

/// Why a failed TLS check skips the target, from the client's error text, or None when the failure is not about TLS.
/// `database_key` is the field of the database; `modes` are the values of tls of the kind, which alone a way out names.
pub fn tls_failure(
    text: &str,
    target: &Object,
    ca_bundle: Option<&str>,
    forward: Option<&str>,
    database_key: &str,
    modes: &[&str],
) -> Option<Failure> {
    let failure = |error: &str, way_out: String| {
        Some(Failure {
            error: error.to_owned(),
            way_out,
        })
    };
    if text.contains("root certificate file \"system\" does not exist") {
        return failure(
            "this psql cannot use the system's CAs",
            "using the system's CAs needs libpq 16 or later; name the CA that signed the server's certificate in \"caFile\""
                .to_owned(),
        );
    }
    let lower = text.to_ascii_lowercase();
    if ["does not support ssl", "does not support it", "doesn't support it"]
        .iter()
        .any(|words| lower.contains(words))
    {
        return Some(no_tls_failure(target, modes));
    }
    let verify = target.get("tls").and_then(Value::as_str) == Some("verify");
    let cleaned = without_names(text, target, database_key);
    if !verify || !cleaned.to_ascii_lowercase().contains("certificate") {
        return None;
    }
    failure(
        "the server's TLS certificate did not verify",
        certificate_way_out(target, ca_bundle, forward, modes),
    )
}
