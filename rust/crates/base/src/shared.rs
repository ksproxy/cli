//! src/kinds/shared.js: what several kinds use.

use crate::js;
use serde_json::Value;

/// The line of AGENT.md for a target with a reviewer.
pub const REVIEWED: &str = "- A command that is not on this list is reviewed before it runs and may be refused.";

/// The most levels of objects and arrays that a call's arguments or a request body may hold, the object itself counted
/// as the first level.
pub const MAX_JSON_DEPTH: usize = 64;

const LEAST_ECHOED: usize = 8;

/// Whether a value holds more than `limit` levels of objects and arrays, found without recursion.
pub fn too_deep(value: &Value, limit: usize) -> bool {
    let Some(first) = children(value) else {
        return false;
    };
    if limit < 1 {
        return true;
    }
    // One iterator for each open level, at most `limit` of them.
    let mut open = vec![first];
    while let Some(top) = open.last_mut() {
        let Some(child) = top.next() else {
            open.pop();
            continue;
        };
        if let Some(inner) = children(child) {
            if open.len() == limit {
                return true;
            }
            open.push(inner);
        }
    }
    false
}

/// Each value as JSON writes it inside a string, where that is not one of the values as it is.
pub fn json_forms(values: &[&str]) -> Vec<String> {
    values
        .iter()
        .map(|value| written(value))
        .filter(|form| !values.contains(&form.as_str()))
        .collect()
}

/// `json_forms` for the body of a service whose JSON writer is not known: as `JSON.stringify` writes it, that with `\/`
/// for a slash, and that with `<`, `>` and `&` written as Go and Rails write them.
pub fn json_body_forms(values: &[&str]) -> Vec<String> {
    let mut forms = Vec::new();
    for value in values {
        let plain = written(value);
        let slashed = plain.replace('/', "\\/");
        let safe = plain
            .replace('<', "\\u003c")
            .replace('>', "\\u003e")
            .replace('&', "\\u0026");
        add(&mut forms, [plain, slashed, safe]);
    }
    forms.retain(|form| !values.contains(&form.as_str()));
    forms
}

/// The forms of a secret value that a server may print, where they differ from the value, each of 8 characters or more:
/// the token alone of `Token abc`, the value without the spaces and line ends at its ends, the `id:key` of an
/// Elasticsearch API key and its key, and each of these and the value percent-encoded and as form text.
pub fn echo_forms(value: &str) -> Vec<String> {
    let key = decoded_key(value);
    let trimmed = value.trim_matches([' ', '\t', '\r', '\n']);
    let after_colon = key.as_deref().and_then(|key| key.split_once(':')).map(|(_, rest)| rest);
    let parts: Vec<&str> = [token_of(value), key.as_deref(), after_colon]
        .into_iter()
        .flatten()
        .collect();
    let long = |text: &str| text.chars().nth(LEAST_ECHOED - 1).is_some();
    let mut bases = Vec::new();
    add(
        &mut bases,
        [value, trimmed]
            .into_iter()
            .chain(parts.iter().copied())
            .filter(|b| long(b))
            .map(Into::into),
    );
    let mut forms = Vec::new();
    add(&mut forms, parts.iter().map(|&part| part.to_owned()));
    for base in &bases {
        add(&mut forms, url_forms(base));
    }
    forms.retain(|form| form != value && long(form));
    forms
}

// What a level of an object or an array holds.
fn children(value: &Value) -> Option<Box<dyn Iterator<Item = &Value> + '_>> {
    match value {
        Value::Array(list) => Some(Box::new(list.iter())),
        Value::Object(object) => Some(Box::new(object.values())),
        _ => None,
    }
}

// The text as JSON writes it inside a string.
fn written(text: &str) -> String {
    let quoted = js::stringify(&Value::from(text));
    quoted.get(1..quoted.len() - 1).unwrap_or_default().to_owned()
}

// Puts each form in once, in the order they come, as a JavaScript Set.
fn add(forms: &mut Vec<String>, more: impl IntoIterator<Item = String>) {
    for form in more {
        if !forms.contains(&form) {
            forms.push(form);
        }
    }
}

// The token of a value that is a scheme word, spaces and the token: /^(?:Bearer|...) +(\S.*)$/i.
fn token_of(value: &str) -> Option<&str> {
    let (word, rest) = value.split_once(' ')?;
    let token = rest.trim_start_matches(' ');
    let scheme = ["bearer", "basic", "token", "apikey", "key"]
        .iter()
        .any(|s| word.eq_ignore_ascii_case(s));
    let starts = token.chars().next().is_some_and(|c| !js::is_space(c));
    let one_line = !token.contains(['\n', '\r', '\u{2028}', '\u{2029}']);
    (scheme && starts && one_line).then_some(token)
}

// The id and the key of an API key that is base64 of "id:key" (Elasticsearch).
fn decoded_key(value: &str) -> Option<String> {
    let plain = value.trim_end_matches('=');
    let in_alphabet = plain.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/_-".contains(&b));
    if plain.is_empty() || !in_alphabet || value.len() - plain.len() > 2 {
        return None;
    }
    let normal = plain.replace('-', "+").replace('_', "/");
    let text = String::from_utf8(js::base64_decode(&normal)).ok()?;
    let printable = text.bytes().all(|b| (b' '..=b'~').contains(&b))
        && text.contains(':')
        && !text.starts_with(':')
        && !text.ends_with(':');
    (printable && js::base64_encode(text.as_bytes()).trim_end_matches('=') == normal).then_some(text)
}

// The ways a server may print a text in a URL: percent-encoded, in the strict way (also "!'()*") and as form text,
// with capital and with small letters, none that is the text itself.
fn url_forms(text: &str) -> Vec<String> {
    let percent = js::encode_uri_component(text);
    let strict = [("!", "%21"), ("'", "%27"), ("(", "%28"), (")", "%29"), ("*", "%2A")]
        .iter()
        .fold(percent.clone(), |out, (sign, code)| out.replace(sign, code));
    let forms = [percent, strict, js::encode_form(text)];
    let small = forms.clone().map(|form| lower_pairs(&form));
    let mut out = Vec::new();
    add(&mut out, forms.into_iter().chain(small));
    out.retain(|form| form != text);
    out
}

// Each %XX with small letters.
fn lower_pairs(form: &str) -> String {
    let mut pieces = form.split('%');
    let mut out = pieces.next().unwrap_or_default().to_owned();
    for piece in pieces {
        out.push('%');
        match piece.split_at_checked(2) {
            Some((pair, rest)) if pair.bytes().all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F')) => {
                out.push_str(&pair.to_ascii_lowercase());
                out.push_str(rest);
            }
            _ => out.push_str(piece),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers;
    use serde_json::json;

    fn texts(value: &Value) -> Result<Vec<&str>, &'static str> {
        value
            .as_array()
            .ok_or("not a list")?
            .iter()
            .map(|v| v.as_str().ok_or("not text"))
            .collect()
    }

    #[test]
    fn too_deep_answers_as_node() {
        answers::check("kinds.shared", "tooDeep", |a| {
            // undefined is no object, though the answer files write it as one.
            let value = if answers::is_undefined(&a[0]) {
                &Value::Null
            } else {
                &a[0]
            };
            Ok(too_deep(value, a[1].as_u64().ok_or("no limit")? as usize).into())
        });
    }

    #[test]
    fn json_forms_answer_as_node() {
        answers::check("kinds.shared", "jsonForms", |a| Ok(json_forms(&texts(&a[0])?).into()));
        answers::check("kinds.shared", "jsonBodyForms", |a| {
            Ok(json_body_forms(&texts(&a[0])?).into())
        });
    }

    #[test]
    fn echo_forms_answers_as_node() {
        answers::check("kinds.shared", "echoForms", |a| {
            Ok(echo_forms(a[0].as_str().ok_or("not text")?).into())
        });
    }

    fn nested(levels: usize) -> Value {
        (0..levels).fold(json!(1), |value, _| Value::Array(vec![value]))
    }

    // test/json-depth.test.js
    #[test]
    fn too_deep_counts_every_object_and_array() {
        assert_eq!(MAX_JSON_DEPTH, 64);
        for value in [Value::Null, json!(1), json!("a".repeat(1000)), json!(true)] {
            assert!(!too_deep(&value, 0));
        }
        for (value, limit, want) in [
            (json!({}), 1, false),
            (json!({}), 0, true),
            (json!([[1]]), 2, false),
            (json!([[1]]), 1, true),
            (json!({"a":[{"b":"[[[["}]}), 3, false),
            (json!({"a":[{"b":"[[[["}]}), 2, true),
            (json!([[]]), 1, true),
            (json!([[]]), 2, false),
            (json!({"a":{},"b":[]}), 1, true),
            (json!({"a":{},"b":[[],{}]}), 3, false),
            (json!({"a":{},"b":[[],{}]}), 2, true),
            (json!({"list": vec![0; 1_000_000]}), 2, false),
            (nested(MAX_JSON_DEPTH), MAX_JSON_DEPTH, false),
            (nested(MAX_JSON_DEPTH + 1), MAX_JSON_DEPTH, true),
        ] {
            assert_eq!(too_deep(&value, limit), want, "{limit}");
        }
        let mut wide: Vec<Value> = (0..10_000).map(|i| json!({"i": i})).collect();
        assert!(!too_deep(&json!({"list": wide}), 3));
        wide[5000] = nested(3);
        assert!(!too_deep(&json!({"list": wide}), 5));
        assert!(too_deep(&json!({"list": wide}), 4));
    }

    #[test]
    fn too_deep_does_not_recurse() {
        let deep = nested(300_000);
        assert!(too_deep(&deep, MAX_JSON_DEPTH));
        // Dropping it would recurse, which is serde_json's way, not the check's.
        std::mem::forget(deep);
    }

    // test/escaped-forms.test.js
    #[test]
    fn json_forms_only_where_they_differ() {
        let given = [
            "plain-value-1",
            "say \"hi\"",
            "back\\slash",
            "tab\there",
            "line\nbreak",
            "bell\u{7}",
        ];
        assert_eq!(
            json_forms(&given),
            [
                "say \\\"hi\\\"",
                "back\\\\slash",
                "tab\\there",
                "line\\nbreak",
                "bell\\u0007"
            ]
        );
        assert!(json_forms(&["café", "€5", "a/b", "a<b>&c"]).is_empty());
        assert_eq!(json_forms(&["a\\b", "a\\\\b"]), ["a\\\\\\\\b"]);
        assert_eq!(json_body_forms(&["q\"/<"]), ["q\\\"/<", "q\\\"\\/<", "q\\\"/\\u003c"]);
        assert!(json_body_forms(&["plain-value-1", "café"]).is_empty());
    }

    // test/secret-like.test.js: echoForms
    #[test]
    fn echo_forms_gives_the_token_the_key_and_the_encodings() {
        assert!(echo_forms("Key abc").is_empty());
        assert!(echo_forms("abcdefgh").is_empty());
        assert!(echo_forms("abcdefghij-_.").is_empty());
        assert_eq!(echo_forms("token  abcdefgh")[0], "abcdefgh");
        assert!(
            !echo_forms("Token abcdefgh\n").contains(&"abcdefgh".to_owned()),
            "a line end after the token"
        );
        assert_eq!(
            echo_forms("aWQwMTprZXkwMTIzNDU2Nzg5"),
            [
                "id01:key0123456789",
                "key0123456789",
                "id01%3Akey0123456789",
                "id01%3akey0123456789"
            ]
        );
        for no_key in ["bm9jb2xvbmhlcmU=", "aWRvbmx5Og==", "//46QUJDREU="] {
            assert!(echo_forms(no_key).iter().all(|form| !form.contains(':')), "{no_key}");
        }
        assert_eq!(
            echo_forms("a b/c!d'e(f)g*h~i"),
            [
                "a%20b%2Fc!d'e(f)g*h~i",
                "a%20b%2Fc%21d%27e%28f%29g%2Ah~i",
                "a+b%2Fc%21d%27e%28f%29g*h%7Ei",
                "a%20b%2fc!d'e(f)g*h~i",
                "a%20b%2fc%21d%27e%28f%29g%2ah~i",
                "a+b%2fc%21d%27e%28f%29g*h%7ei",
            ]
        );
    }
}
