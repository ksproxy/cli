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
fn without_names(text: &str, target: &Object) -> String {
    let mut names: Vec<&str> = ["host", "user", "database"]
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

fn certificate_way_out(target: &Object, ca_bundle: Option<&str>, forward: Option<&str>) -> String {
    let host = checked_host(target, forward);
    if target.get("caFile") != Some(&Value::Null) {
        return format!(
            "the certificate was checked against the CA in \"caFile\" and {host}; check that \"caFile\" names the CA that signed it, and that the certificate names this host"
        );
    }
    if ca_bundle.is_some() {
        return format!(
            "the certificate was checked against the system's CAs, those of NODE_EXTRA_CA_CERTS, the extra CAs and {host}; check that \"extraCaFiles\" or --extra-ca-file names the CA that signed it, name it in \"caFile\", or set \"tls\" to \"require\" or \"prefer\" to skip the check"
        );
    }
    format!(
        "the certificate was checked against the system's CAs and {host}; name the CA that signed it in \"caFile\", or set \"tls\" to \"require\" or \"prefer\" to skip the check"
    )
}

/// Why a failed TLS check skips the target, from the client's standard error, or None when the failure is not about TLS.
pub fn tls_failure(text: &str, target: &Object, ca_bundle: Option<&str>, forward: Option<&str>) -> Option<Failure> {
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
        let tls = target.get("tls").map_or_else(|| "undefined".to_owned(), js::to_text);
        return failure(
            "the server does not offer TLS",
            format!("\"tls\" is \"{tls}\", which needs TLS; set \"tls\" to \"prefer\" to connect without it"),
        );
    }
    let verify = target.get("tls").and_then(Value::as_str) == Some("verify");
    if !verify || !without_names(text, target).to_ascii_lowercase().contains("certificate") {
        return None;
    }
    failure(
        "the server's TLS certificate did not verify",
        certificate_way_out(target, ca_bundle, forward),
    )
}
