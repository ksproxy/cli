//! The header name that the header form of auth uses, of src/kinds/engines/http.js.

use crate::checks::header_group;
use serde_json::Value;

/// The names ksproxy or Node set themselves: a credential in a header of one of these would not be sent.
const FORBIDDEN_HEADERS: [&str; 11] = [
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "cookie",
    "authorization",
    "accept",
    "content-type",
    "proxy-authorization",
    "proxy-connection",
    "trailer",
];

/// /^[A-Za-z0-9-]{1,64}$/
fn is_header_name(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Why `name` may not be the header of a login: letters, digits and "-", never one ksproxy sets itself, and never one
/// that makes a server act on another method, path or host than the rule allowed.
pub fn header_name_problem(name: &Value) -> Option<String> {
    let name = name.as_str().filter(|name| is_header_name(name));
    if name.is_some_and(|name| header_group(name) == Some("route")) {
        return Some(
            "is a name that can make the server use another method, path or host than the rule allowed, so it is refused"
                .into(),
        );
    }
    let allowed = name.is_some_and(|name| !FORBIDDEN_HEADERS.contains(&name.to_ascii_lowercase().as_str()));
    (!allowed).then(|| {
        format!(
            "must be letters, digits and \"-\", and not one of {}",
            FORBIDDEN_HEADERS.join(", ")
        )
    })
}

/// The warning for a header name of auth that ksproxy or the server reads for another purpose than a login and that
/// `header_name_problem` lets through: none or one text, by field.
pub fn header_name_warnings(name: &str, field: &str) -> Vec<String> {
    match header_group(name) {
        Some("connection" | "body" | "login" | "who") => vec![format!(
            "{field}: this header name is read by ksproxy, the server or a proxy for another purpose than a login; it may not do what you expect"
        )],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests;
