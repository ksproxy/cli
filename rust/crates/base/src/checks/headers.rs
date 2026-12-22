//! The header fields of src/checks.js: the names of an http target and of a remote mcp server, with one table of the
//! refused ones.

use super::{Checked, InventoryError};
use super::{check_secret_variable, secret_strength};
use crate::Object;
use crate::js;
use serde_json::Value;
use std::collections::BTreeMap;

/// The most entries of `headers` and of `secretHeaders`.
pub const MAX_HEADERS: [(&str, usize); 2] = [("secretHeaders", 8), ("headers", 16)];

/// The group of a header name that ksproxy sets itself or that changes what a server does with a request: None for
/// any other name.
pub fn header_group(name: &str) -> Option<&'static str> {
    let n = js::lower(name);
    let one_of = |names: &[&str]| names.contains(&n.as_str());
    let group = if one_of(&[
        "host",
        "connection",
        "keep-alive",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
        "expect",
        "content-length",
    ]) || n.starts_with("proxy-")
    {
        "connection"
    } else if one_of(&["accept", "accept-encoding", "content-type", "content-encoding", "range"]) {
        "body"
    } else if one_of(&["authorization", "cookie", "cookie2", "set-cookie"]) {
        "login"
    } else if one_of(&[
        "x-http-method-override",
        "x-http-method",
        "x-method-override",
        "x-original-method",
        "x-original-url",
        "x-original-uri",
        "x-rewrite-url",
        "x-http-host-override",
        "x-original-host",
        "x-host",
    ]) {
        "route"
    } else if one_of(&["origin", "referer", "forwarded", "via", "x-real-ip"])
        || n.starts_with("x-forwarded-")
        || n.starts_with("sec-")
    {
        "who"
    } else if n.starts_with("mcp-") || n == "last-event-id" {
        "mcp"
    } else {
        return None;
    };
    Some(group)
}

/// Why a header name may not be given, or None. `mcp`: the target is a remote MCP server; `plain`: the header is one
/// of `headers`.
pub fn header_name_refusal(name: &str, mcp: bool, plain: bool) -> Option<&'static str> {
    let group = header_group(name)?;
    // An http target takes the names of an MCP server, and a plain "accept" in place of ksproxy's own.
    if (group == "mcp" && !mcp) || (group == "body" && js::lower(name) == "accept" && plain && !mcp) {
        return None;
    }
    Some(match group {
        "connection" => "is set by ksproxy or by Node for the connection, so it is refused",
        "body" => "is set by ksproxy for the body and the answer, so it is refused",
        "login" => "is a login: give it through \"auth\", not as a header",
        "route" => {
            "is a name that can make the server use another method, path or host than the rule allowed, so it is refused"
        }
        "who" => "says who asks or from where, so it is refused",
        _ => "is set by ksproxy for an MCP server, so it is refused",
    })
}

/// The place of the header number `n` in a message: `headers["X-Key"]`, or its number when its name is no header name.
pub fn header_place(field: &str, name: &str, n: usize) -> String {
    if is_header_name(name) {
        format!("{field}[\"{name}\"]")
    } else {
        format!("{field}[#{}]", n + 1)
    }
}

/// The header fields of an entry, checked: an object with those that the entry has. It never names a value.
pub fn check_header_fields(entry: &Object, place: &str, mcp: bool) -> Checked<Object> {
    let mut out = Object::new();
    // The place of each name, by its small letters.
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    let fail = |text: String| Err(InventoryError(text));
    for (field, limit) in MAX_HEADERS {
        let Some(given) = entry.get(field) else {
            continue;
        };
        let Some(given) = given.as_object().filter(|given| (1..=limit).contains(&given.len())) else {
            return fail(format!("{place}: {field}: must be an object of 1 to {limit} entries"));
        };
        let mut checked = Object::new();
        for (n, (name, value)) in given.iter().enumerate() {
            let at = format!("{place}: {}", header_place(field, name, n));
            if !is_header_name(name) {
                return fail(format!(
                    "{at}: a header name is letters, digits and \"-\", 1 to 64 characters"
                ));
            }
            if let Some(refusal) = header_name_refusal(name, mcp, field == "headers") {
                return fail(format!("{at}: {refusal}"));
            }
            if let Some(before) = seen.insert(js::lower(name), header_place(field, name, n)) {
                return fail(format!(
                    "{at}: the name is also given in {before}; names that differ only in letter case are the same name"
                ));
            }
            if field == "secretHeaders" {
                check_secret_variable(value, &at, "the header value")?;
            } else {
                let printable =
                    |text: &&str| (1..=256).contains(&text.len()) && text.bytes().all(|b| (b' '..=b'~').contains(&b));
                let Some(text) = value.as_str().filter(printable).filter(|text| *text == js::trim(text)) else {
                    return fail(format!(
                        "{at}: must be 1 to 256 printable ASCII characters, with no space at its ends"
                    ));
                };
                if secret_strength(name, text) == Some("strong") {
                    return fail(format!(
                        "{at}: looks like a secret; remember it with ksproxy secrets set NAME and name it in \"credentials\": {{ \"headers\": {{ ... }} }}"
                    ));
                }
            }
            checked.insert(name.clone(), value.clone());
        }
        out.insert(field.into(), checked.into());
    }
    Ok(out)
}

/// The warnings for the plain headers that may hold a secret, by place, never the value.
pub fn header_warnings(headers: Option<&Object>, field: &str) -> Vec<String> {
    let weak = |name: &str, value: &Value| secret_strength(name, value.as_str().unwrap_or_default()) == Some("weak");
    let warnings = headers
        .into_iter()
        .flatten()
        .enumerate()
        .filter(|(_, (name, value))| weak(name, value));
    warnings
        .map(|(n, (name, _))| {
            format!(
                "{}: looks like a secret; a plain value is sent as written and is not hidden, so a secret belongs in \"credentials\": {{ \"headers\": {{ ... }} }}",
                header_place(field, name, n)
            )
        })
        .collect()
}

// /^[A-Za-z0-9-]{1,64}$/
fn is_header_name(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers::{self, Thrown};

    fn text(value: &Value) -> Result<&str, Thrown> {
        value.as_str().ok_or_else(|| "not text".into())
    }

    #[test]
    fn headers_answer_as_node() {
        answers::check("checks", "headerGroup", |a| {
            Ok(header_group(text(&a[0])?).map_or(Value::Null, Into::into))
        });
        answers::check("checks", "headerNameRefusal", |a| {
            let refusal = header_name_refusal(text(&a[0])?, a[1]["mcp"] == true, a[1]["plain"] == true);
            Ok(refusal.map_or(Value::Null, Into::into))
        });
        answers::check("checks", "checkHeaderFields", |a| {
            let checked = check_header_fields(a[0].as_object().ok_or("no object")?, text(&a[1])?, a[2]["mcp"] == true);
            Ok(checked.map_err(|e| Thrown::from(e.0))?.into())
        });
        answers::check("checks", "headerWarnings", |a| {
            let field = a.get(1).and_then(Value::as_str).unwrap_or("headers");
            Ok(header_warnings(a[0].as_object(), field).into())
        });
    }

    #[test]
    fn a_header_name_is_given_once_and_a_secret_never_as_a_plain_value() {
        let entry = |value: Value| value.as_object().unwrap().clone();
        let check = |value: Value| check_header_fields(&entry(value), "w", false).map_err(|e| e.0);
        use serde_json::json;
        assert_eq!(
            check(json!({"headers": {"Accept": "x", "A": "1"}, "secretHeaders": {"B": "VAR"}})).map(|o| o.len()),
            Ok(2)
        );
        assert_eq!(
            check(json!({"headers": {}})).unwrap_err(),
            "w: headers: must be an object of 1 to 16 entries"
        );
        assert_eq!(
            check(json!({"secretHeaders": [1]})).unwrap_err(),
            "w: secretHeaders: must be an object of 1 to 8 entries"
        );
        assert_eq!(
            check(json!({"headers": {"a b": "1"}})).unwrap_err(),
            "w: headers[#1]: a header name is letters, digits and \"-\", 1 to 64 characters"
        );
        assert_eq!(
            check(json!({"secretHeaders": {"X-A": "V"}, "headers": {"x-a": "1"}})).unwrap_err(),
            "w: headers[\"x-a\"]: the name is also given in secretHeaders[\"X-A\"]; names that differ only in letter case are the same name"
        );
        for value in [json!(" a"), json!("a "), json!(""), json!(1), json!("é")] {
            assert_eq!(
                check(json!({"headers": {"A": value}})).unwrap_err(),
                "w: headers[\"A\"]: must be 1 to 256 printable ASCII characters, with no space at its ends"
            );
        }
        assert!(
            check(json!({"headers": {"A": "ghp_abc"}}))
                .unwrap_err()
                .starts_with("w: headers[\"A\"]: looks like a secret; remember it")
        );
    }
}
