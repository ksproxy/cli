//! "Does this look like a secret?" of src/checks.js: one answer for every field that ksproxy writes down or shows.

use crate::Object;
use crate::allowlist::{Allow, allow_warnings};
use crate::js;
use serde_json::Value;
use std::collections::HashSet;

/// Whether a name (of a header, a variable or a query) says that its value is a secret.
pub fn name_looks_secret(name: &str) -> bool {
    let parts = parts_of(name);
    let is = |part: &str, word: &str| part == word;
    let has = |part: &str| parts.iter().any(|p| is(p, part));
    if has("webhook") && has("url") {
        return true;
    }
    if parts.last().is_none_or(|last| is_one(&NEVER_LAST, last)) {
        return false;
    }
    parts.iter().enumerate().any(|(i, part)| {
        let before = i.checked_sub(1).and_then(|at| parts.get(at)).map(String::as_str);
        is_one(&NAME_WORDS, part)
            || (["key", "code"].contains(&singular(part)) && before.is_some_and(|b| KEY_BEFORE.contains(&b)))
            || (part.len() > 6
                && LONG_WORDS
                    .iter()
                    .any(|word| part.strip_suffix('s').unwrap_or(part).ends_with(word) || part.ends_with(word)))
            || (part == "auth" && before.is_some_and(|b| AUTH_AFTER.contains(&b)))
            || (part == "connection" && parts.get(i + 1).is_some_and(|next| singular(next) == "string"))
    })
}

/// "value" when the value is a secret by its form, "name" when the name says so, "maybe" when the value is long and
/// random, else None. The value is never part of an answer.
pub fn secret_like(name: &str, value: &str) -> Option<&'static str> {
    if value_looks_secret(value) {
        Some("value")
    } else if name_looks_secret(name) {
        Some("name")
    } else {
        looks_random(value).then_some("maybe")
    }
}

/// How sure a field is that it holds a secret: "strong", "weak" or None.
pub fn secret_strength(name: &str, value: &str) -> Option<&'static str> {
    const LEAST_NAMED: usize = 12;
    let found = secret_like(name, value)?;
    let strong = found == "value" || (found == "name" && js::len(value) >= LEAST_NAMED);
    Some(if strong { "strong" } else { "weak" })
}

/// The pieces of a text that rules, descriptions and command words are checked by.
pub fn text_pieces(text: &str) -> Vec<String> {
    let words: Vec<&str> = split_at(text, "=()'\"").collect();
    let slashed = words
        .iter()
        .flat_map(|word| word.split('/').filter(|piece| !piece.is_empty()));
    let mut known = HashSet::new();
    std::iter::once(text)
        .chain(words.iter().copied())
        .chain(slashed)
        .filter(|piece| known.insert(*piece))
        .map(str::to_owned)
        .collect()
}

/// Whether a text holds a secret by its form.
pub fn text_holds_secret(text: &str) -> bool {
    const LEAST_SCHEME_TOKEN: usize = 12;
    let words: Vec<&str> = split_at(text, "'\"()").collect();
    let pieces = text_pieces(text);
    let mut all = pieces.iter().map(String::as_str).chain(words.iter().copied());
    if all.any(|piece| secret_like("", piece) == Some("value")) {
        return true;
    }
    let scheme = |word: &str| {
        ["bearer", "basic", "token"]
            .iter()
            .any(|s| word.eq_ignore_ascii_case(s))
    };
    let followed = words
        .windows(2)
        .any(|pair| matches!(pair, [word, next] if scheme(word) && js::len(next) >= LEAST_SCHEME_TOKEN));
    followed
        || words.iter().any(|word| {
            let named = word.split_once('=').filter(|(name, _)| !name.is_empty());
            named.is_some_and(|(name, value)| secret_strength(name, value) == Some("strong"))
        })
}

/// The warnings of a target for the texts that the agent reads: its description and each rule of allow and block.
pub fn secret_text_warnings(target: &Object) -> Vec<String> {
    let warning = |field: String| {
        format!(
            "{field}: holds a text that looks like a secret; the agent reads it, so name a variable for the secret instead"
        )
    };
    let mut warnings = Vec::new();
    if target
        .get("description")
        .and_then(Value::as_str)
        .is_some_and(text_holds_secret)
    {
        warnings.push(warning("description".into()));
    }
    for field in ["allow", "block"] {
        let rules = target
            .get(field)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate();
        warnings.extend(
            rules
                .filter(|(_, rule)| rule_holds_secret(rule))
                .map(|(i, _)| warning(format!("{field}[{i}]"))),
        );
    }
    warnings
}

/// Every warning of start and check for a target: `own`, those of its kind (None: those of its allow rules), then
/// those for a description or a rule that holds a secret.
pub fn target_warnings(own: Option<Vec<String>>, target: &Object) -> Vec<String> {
    let mut warnings = own.unwrap_or_else(|| {
        let allow = target.get("allow").and_then(|allow| Allow::read(allow).ok());
        allow.map_or_else(Vec::new, |allow| allow_warnings(&allow))
    });
    warnings.extend(secret_text_warnings(target));
    warnings
}

const NAME_WORDS: [&str; 23] = [
    "authorization",
    "bearer",
    "token",
    "secret",
    "password",
    "passwd",
    "pass",
    "pwd",
    "passphrase",
    "passcode",
    "pat",
    "cred",
    "credential",
    "jwt",
    "assertion",
    "cookie",
    "sig",
    "signature",
    "dsn",
    "apikey",
    "accesskey",
    "secretkey",
    "apikey",
];
const LONG_WORDS: [&str; 10] = [
    "password",
    "passwd",
    "passphrase",
    "passcode",
    "secret",
    "token",
    "apikey",
    "accesskey",
    "secretkey",
    "credential",
];
const AUTH_AFTER: [&str; 1] = ["rediscli"];
const KEY_BEFORE: [&str; 11] = [
    "api",
    "app",
    "application",
    "access",
    "secret",
    "private",
    "auth",
    "signing",
    "encryption",
    "master",
    "license",
];
const NEVER_LAST: [&str; 12] = [
    "type", "name", "user", "email", "mode", "affinity", "version", "id", "url", "host", "region", "file",
];
const VALUE_STARTS: [&str; 10] = [
    "eyJ",
    "ghp_",
    "github_pat_",
    "glpat-",
    "glsa_",
    "hvs.",
    "npm_",
    "xox",
    "AKIA",
    "-----BEGIN",
];

fn singular(word: &str) -> &str {
    word.strip_suffix('s').unwrap_or(word)
}

fn is_one(set: &[&str], word: &str) -> bool {
    set.contains(&word) || set.contains(&singular(word))
}

// The parts of a name, cut at "-", "_", other signs and capital letters, in lower case: X-ApiKeys, OPENAI_API_KEYS.
fn parts_of(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut cut = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|at| chars.get(at));
        let after = chars.get(i + 1);
        // Before a capital that follows a small letter or a digit, and before the last capital of a run that a small
        // letter follows.
        let small_before = before.is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        let ends_run = before.is_some_and(char::is_ascii_uppercase) && after.is_some_and(char::is_ascii_lowercase);
        if c.is_ascii_uppercase() && (small_before || ends_run) {
            cut.push('-');
        }
        cut.push(c);
    }
    cut.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

// The pieces between white space and the signs given.
fn split_at<'a>(text: &'a str, signs: &'a str) -> impl Iterator<Item = &'a str> {
    text.split(move |c: char| js::is_space(c) || signs.contains(c))
        .filter(|piece| !piece.is_empty())
}

// The names of a query in a text, ?name=value or &name=value, as `/[?&]([^=&#\s]+)=/g` finds them: a "?" stays in a
// name.
fn query_has_secret_name(text: &str) -> bool {
    let mut rest = text;
    while let Some(at) = rest.find(['?', '&']) {
        let after = rest.split_at(at + 1).1;
        let Some(end) = after.find(|c: char| matches!(c, '=' | '&' | '#') || js::is_space(c)) else {
            break;
        };
        let (name, next) = after.split_at(end);
        if !name.is_empty() && next.starts_with('=') && name_looks_secret(name) {
            return true;
        }
        rest = next;
    }
    false
}

// An address with a user part, or with a query name that looks like a secret. Read without the package `url`: of what
// makes `new URL` fail, the port and the host are checked (rust/DIFFERENCES.md).
fn address_holds_secret(text: &str) -> bool {
    let Some((scheme, rest)) = text.split_once("://") else {
        return false;
    };
    let lead = scheme.bytes().next().is_some_and(|b| b.is_ascii_alphabetic());
    if !lead || !scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b)) {
        return false;
    }
    // `new URL` drops tabs and newlines everywhere, and control characters and spaces at both ends.
    let rest: String = rest
        .trim_end_matches(|c| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let rest = rest.as_str();
    let special = ["http", "https", "ws", "wss", "ftp"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s));
    let rest = if special {
        rest.trim_start_matches(['/', '\\'])
    } else {
        rest
    };
    let end = rest.find(|c| matches!(c, '/' | '?' | '#') || (special && c == '\\'));
    let authority = end.map_or(rest, |at| rest.split_at(at).0);
    let (user, host_port) = authority
        .rsplit_once('@')
        .map_or((None, authority), |(user, host)| (Some(user), host));
    let (host, port) = match host_port.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => (host, port),
        _ => (host_port, ""),
    };
    let bad_port = !port.is_empty() && (!port.bytes().all(|b| b.is_ascii_digit()) || port.parse::<u16>().is_err());
    let bracketed = host.starts_with('[') && host.ends_with(']');
    let bad_host = !bracketed && host.contains(|c: char| c <= ' ' || "<>[]^|:".contains(c));
    let no_host = host.is_empty() && (special || user.is_some());
    if bad_port || bad_host || no_host {
        return false;
    }
    user.is_some_and(|user| !user.is_empty() && user != ":") || query_has_secret_name(text)
}

// A secret by its own form: a scheme word and a long word, a known start of a token, an address as above.
fn value_looks_secret(value: &str) -> bool {
    const LEAST_SCHEME_TOKEN: usize = 12;
    const LEAST_SK: usize = 20;
    let scheme_word = value.split_once(' ').is_some_and(|(word, token)| {
        let scheme = ["bearer", "basic", "token"]
            .iter()
            .any(|s| word.eq_ignore_ascii_case(s));
        scheme && js::len(token) >= LEAST_SCHEME_TOKEN && !token.contains(js::is_space)
    });
    scheme_word
        || (value.starts_with("sk-") && js::len(value) >= LEAST_SK)
        || VALUE_STARTS.iter().any(|start| value.starts_with(start))
        || address_holds_secret(value)
}

// A long text of letters and digits with no space, "/", ":" or ".", that is no UUID: it may be a key.
fn looks_random(value: &str) -> bool {
    const LEAST_MAYBE: usize = 20;
    let uuid = value.len() == 36
        && value.char_indices().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == '-'
            } else {
                c.is_ascii_hexdigit()
            }
        });
    js::len(value) >= LEAST_MAYBE
        && !value.contains(|c| js::is_space(c) || matches!(c, '/' | ':' | '.'))
        && value.bytes().any(|b| b.is_ascii_alphabetic())
        && value.bytes().any(|b| b.is_ascii_digit())
        && !uuid
}

// Whether any text of a rule holds a secret: a rule of an mcp target is an object with texts in it.
fn rule_holds_secret(rule: &Value) -> bool {
    match rule {
        Value::String(text) => text_holds_secret(text),
        Value::Array(items) => items.iter().any(rule_holds_secret),
        Value::Object(object) => object.values().any(rule_holds_secret),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers::{self, Thrown};

    fn text(value: &Value) -> Result<&str, Thrown> {
        value.as_str().ok_or_else(|| "not text".into())
    }

    fn or_null(found: Option<&str>) -> Value {
        found.map_or(Value::Null, Into::into)
    }

    #[test]
    fn secret_like_answers_as_node() {
        answers::check("checks", "nameLooksSecret", |a| {
            Ok(name_looks_secret(a[0].as_str().unwrap_or_default()).into())
        });
        answers::check("checks", "secretLike", |a| {
            Ok(or_null(secret_like(
                a[0].as_str().unwrap_or_default(),
                a[1].as_str().unwrap_or_default(),
            )))
        });
        answers::check("checks", "secretStrength", |a| {
            Ok(or_null(secret_strength(
                a[0].as_str().unwrap_or_default(),
                a[1].as_str().unwrap_or_default(),
            )))
        });
        answers::check("checks", "textPieces", |a| Ok(text_pieces(text(&a[0])?).into()));
        answers::check("checks", "textHoldsSecret", |a| {
            Ok(a[0].as_str().is_some_and(text_holds_secret).into())
        });
        answers::check("checks", "secretTextWarnings", |a| {
            Ok(secret_text_warnings(a[0].as_object().ok_or("no object")?).into())
        });
        answers::check("checks", "targetWarnings", |a| {
            Ok(target_warnings(None, a[1].as_object().ok_or("no object")?).into())
        });
    }

    // test/secret-like.test.js
    #[test]
    fn the_forms_and_the_names_of_secrets() {
        for name in [
            "Cf-Access-Jwt-Assertion",
            "OPENAI_API_KEYS",
            "X-ApiKeys",
            "mypassword",
            "webhook_url",
            "rediscliAuth",
            "connectionString",
            "pass",
        ] {
            assert!(name_looks_secret(name), "{name}");
        }
        for name in [
            "",
            "token_type",
            "password_file",
            "key",
            "monkey_key",
            "author",
            "compass",
        ] {
            assert!(!name_looks_secret(name), "{name}");
        }
        for value in [
            "Bearer abcdefghijkl",
            "sk-aaaaaaaaaaaaaaaaa",
            "ghp_x",
            "-----BEGIN",
            "postgres://u:p@db1/x",
            "https://example.com/x?api_key=1",
        ] {
            assert_eq!(secret_like("", value), Some("value"), "{value}");
        }
        for value in [
            "Bearer abc",
            "sk-short",
            "https://example.com/x?page=1",
            "postgres://db1/x",
            "not a url ://u@h",
            "http://u@:99999/",
        ] {
            assert_eq!(secret_like("", value), None, "{value}");
        }
        assert_eq!(secret_like("", "a1b2c3d4e5f6a7b8c9d0"), Some("maybe"));
        assert_eq!(secret_like("", "12345678-1234-1234-1234-123456789012"), None);
        assert_eq!(secret_strength("token", "short"), Some("weak"));
        assert_eq!(secret_strength("token", "twelve-chars"), Some("strong"));
        assert_eq!(secret_strength("", "a1b2c3d4e5f6a7b8c9d0"), Some("weak"));
        assert!(text_holds_secret("Authorization: Bearer abcdefghijkl"));
        assert!(text_holds_secret("x password=abcdefghijkl y"));
        assert!(!text_holds_secret("password=short"));
    }

    // The answers of Node's `new URL` and of its QUERY_NAME.
    #[test]
    fn an_address_is_read_as_node_reads_it() {
        for value in [
            "https://web1/?api?key=abc",
            "https://web1/?a=1&x?token=abc",
            "postgres://u:p@db\t1/x",
            "postgres://u:p@db1\n/x",
            "https://u:p@web1\u{1}",
            "https://u\t:\r\n@web1",
            "https://u:p@web1 \u{0}",
        ] {
            assert_eq!(secret_like("", value), Some("value"), "{value:?}");
        }
        for value in [
            "https://web1/?page?x=1",
            "https://web1/?=token",
            "https://web1/?token#=1",
            "\u{1} https://u:p@web1",
            "ht\ttps://u:p@web1",
        ] {
            assert_eq!(secret_like("", value), None, "{value:?}");
        }
    }

    // A rule or a description can hold very many words.
    #[test]
    fn many_different_words_are_cut_quickly() {
        let text = (0..40_000).map(|n| format!("w{n}")).collect::<Vec<_>>().join(" ");
        let start = std::time::Instant::now();
        assert_eq!(text_pieces(&text).len(), 40_001);
        // 0.2 s here; comparing each piece with every other takes 27 s.
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            start.elapsed()
        );
    }
}
