//! "Does this look like a secret?" of src/checks.js: one answer for every field that ksproxy writes down or shows.

use crate::Object;
use crate::allowlist::{Allow, allow_warnings};
use crate::js;
use crate::js::url;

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

/// Whether a field surely holds a secret (`secretStrength` gives "strong"): a value that is one, or a name that says so
/// with a value of 12 characters or more. A field that takes plain values refuses these.
pub fn is_strong_secret(name: &str, value: &str) -> bool {
    const LEAST_NAMED: usize = 12;
    match secret_like(name, value) {
        Some("value") => true,
        Some("name") => js::len(value) >= LEAST_NAMED,
        _ => false,
    }
}

/// Every warning of start and check for a target: `own`, those of its kind, or None: those of its allow rules.
pub fn target_warnings(own: Option<Vec<String>>, target: &Object) -> Vec<String> {
    own.unwrap_or_else(|| {
        let allow = target.get("allow").and_then(|allow| Allow::read(allow).ok());
        allow.map_or_else(Vec::new, |allow| allow_warnings(&allow))
    })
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

// An address with a user part, or with a query name that looks like a secret; an address is what starts with a scheme
// and "://" and `new URL` reads.
fn address_holds_secret(text: &str) -> bool {
    let Some((scheme, _)) = text.split_once("://") else {
        return false;
    };
    let lead = scheme.bytes().next().is_some_and(|b| b.is_ascii_alphabetic());
    if !lead || !scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b)) {
        return false;
    }
    url::parse(text)
        .is_some_and(|url| !url.username().is_empty() || !url.password().is_empty() || query_has_secret_name(text))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers;
    use serde_json::Value;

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
            let strong = is_strong_secret(a[0].as_str().unwrap_or_default(), a[1].as_str().unwrap_or_default());
            Ok(or_null(strong.then_some("strong")))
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
    }

    // The recorded answers of targetWarnings hold no warning: here one rule of the allow list gives one.
    #[test]
    fn the_warnings_of_a_target_without_its_own_are_those_of_its_allow_rules() {
        let target = serde_json::json!({"allow": ["regex((a+)+b)"]});
        let warnings = target_warnings(None, target.as_object().unwrap());
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("slow"), "{warnings:?}");
    }

    // test/secret-like.test.js
    #[test]
    fn a_strength_is_strong_or_nothing() {
        for (name, value) in [("X-Foo", "ghp_abcdefghij"), ("X-Api-Key", "abcdefghijkl")] {
            assert!(is_strong_secret(name, value), "{name} {value}");
        }
        for (name, value) in [
            ("X-Api-Key", "abcdefghijk"),
            ("X-Atlassian-Token", "no-check"),
            ("X-Csrf-Token", "Fetch"),
            ("X-Foo", "abcdefghij0123456789"),
            ("X-Foo", "team1"),
            ("X-Api-Key", ""),
        ] {
            assert!(!is_strong_secret(name, value), "{name} {value}");
        }
        // Nothing is said about a text that looks like a secret.
        let target = serde_json::json!({"allow": ["GET /a"], "description": "ghp_abcdefghij", "block": []});
        assert!(target_warnings(None, target.as_object().unwrap()).is_empty());
        assert_eq!(
            target_warnings(Some(vec!["one".into()]), target.as_object().unwrap()),
            ["one"]
        );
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
}
