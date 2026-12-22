//! The small functions of src/credentials.js about references, which several parts use. A reference is the name of a
//! variable, or for a source of `credentials` a text with a space: `secret NAME`, `env NAME`, `file (...)`.

use crate::js::{self, path};
use serde_json::Value;

/// The variable that a reference or a variable's name stands for, or None for a source that has none.
pub fn secret_name_of(reference: &str) -> Option<&str> {
    if !reference.contains(' ') {
        return Some(reference);
    }
    let name = reference
        .strip_prefix("secret ")
        .or_else(|| reference.strip_prefix("env "))?;
    // /^(?:secret|env) (.+)$/: something, on one line.
    (!name.is_empty() && !name.contains(['\n', '\r', '\u{2028}', '\u{2029}'])).then_some(name)
}

/// Whether a reference stands for a plain user name of credentials, which is no secret.
pub fn is_plain_user(reference: &str) -> bool {
    reference.starts_with("user (")
}

/// What a text calls the value of the key of credentials that stands in a field: the name of an old field as it is,
/// else the key with the source, never a path or the line of bash.
pub fn shown_ref(key: &str, reference: &str) -> String {
    let Some((source, _)) = reference.split_once(' ') else {
        return reference.to_owned();
    };
    let shown = if secret_name_of(reference).is_none() {
        source
    } else {
        reference
    };
    format!("credentials.{key} ({shown})")
}

/// Whether the field kubeconfig, identityFile or clientConfig of a validated entry holds the reference of a source,
/// not a path: a path there is always absolute, and no reference starts with "/".
pub fn is_secret_ref(value: &Value) -> bool {
    value.as_str().is_some_and(|value| !path::is_absolute(value))
}

/// What the text of a missing secret or variable names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotSet {
    pub name: String,
    /// A variable of env, which the store cannot give.
    pub env: bool,
    /// A whole file, which only --from-file sets.
    pub file: bool,
}

/// Whether a line of start or doctor ends with the text of a missing secret or variable, after the key of credentials
/// that named it; a text of another program that only ends alike is not one.
pub fn not_set_name(message: &str) -> Option<NotSet> {
    const TRIED: &str = "; the key alone was tried: ";
    // With the error of a try with the key alone before it, on the same line.
    let after_try = message.match_indices(TRIED).filter_map(|(at, _)| {
        let (before, after) = message.split_at(at);
        (!before.contains('\n')).then(|| after.get(TRIED.len()..))?
    });
    std::iter::once(message)
        .chain(after_try)
        .find_map(|line| missing(line).or_else(|| missing(after_field(line)?)))
}

// What follows the key of credentials, or the variable of env, that a text starts with.
fn after_field(line: &str) -> Option<&str> {
    let within = |name: &str| js::len(name) <= 80 && !name.contains('\n');
    if let Some(rest) = line.strip_prefix("env[") {
        let (name, rest) = rest.split_once(']')?;
        return rest.strip_prefix(": ").filter(|_| within(name));
    }
    let rest = line
        .strip_prefix("tunnel.")
        .unwrap_or(line)
        .strip_prefix("credentials.")?;
    let (key, rest) = rest.split_once(':')?;
    rest.strip_prefix(' ').filter(|_| !key.is_empty() && within(key))
}

// /^[A-Za-z_]\w{0,127}$/
fn is_name(name: &str) -> bool {
    let lead = name
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_');
    lead && name.len() <= 128 && name.chars().all(js::is_word)
}

fn missing(text: &str) -> Option<NotSet> {
    let found = |name: &str, env: bool, file: bool| {
        is_name(name).then(|| NotSet {
            name: name.into(),
            env,
            file,
        })
    };
    if let Some(rest) = text.strip_prefix("secrets ") {
        let (name, rest) = rest.split_once(" is not set; run ksproxy secrets set ")?;
        return match rest.strip_prefix(name)? {
            "" => found(name, false, false),
            " --from-file PATH" => found(name, false, true),
            _ => None,
        };
    }
    let name = text.strip_suffix(" is not set")?;
    match name.strip_prefix("env ") {
        Some(name) => found(name, true, false),
        None => found(name, false, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers;
    use serde_json::Value;

    #[test]
    fn a_reference_is_a_name_or_a_source() {
        for (reference, name, shown) in [
            ("WEB1_PASSWORD", Some("WEB1_PASSWORD"), "WEB1_PASSWORD"),
            (
                "secret WEB1_PASSWORD",
                Some("WEB1_PASSWORD"),
                "credentials.password (secret WEB1_PASSWORD)",
            ),
            ("env DB URI", Some("DB URI"), "credentials.password (env DB URI)"),
            ("file (the key)", None, "credentials.password (file)"),
            ("bash (1)", None, "credentials.password (bash)"),
            ("secret ", None, "credentials.password (secret)"),
            ("secret a\nb", None, "credentials.password (secret)"),
        ] {
            assert_eq!(secret_name_of(reference), name, "{reference:?}");
            assert_eq!(shown_ref("password", reference), shown, "{reference:?}");
        }
        assert!(is_plain_user("user (x)"));
        assert!(!is_plain_user("env user"));
    }

    #[test]
    fn secret_refs_and_missing_names_answer_as_node() {
        answers::check("secret-file", "isSecretRef", |a| Ok(is_secret_ref(&a[0]).into()));
        answers::check("secret-sources", "notSetName", |a| {
            let found = not_set_name(a[0].as_str().ok_or("not text")?);
            Ok(found.map_or(
                Value::Null,
                |f| serde_json::json!({"name": f.name, "env": f.env, "file": f.file}),
            ))
        });
    }

    #[test]
    fn a_missing_name_is_found_only_at_the_end_of_a_line_of_ksproxy() {
        let name = |text: &str| not_set_name(text).map(|f| (f.name, f.env, f.file));
        let secret = "secrets P is not set; run ksproxy secrets set P";
        assert_eq!(name(secret), Some(("P".into(), false, false)));
        assert_eq!(
            name(&format!("{secret} --from-file PATH")),
            Some(("P".into(), false, true))
        );
        for before in [
            "x; the key alone was tried: ",
            "credentials.password: ",
            "tunnel.credentials.password: ",
            "env[TOKEN]: ",
            "env[]: ",
        ] {
            assert_eq!(
                name(&format!("{before}env P is not set")),
                Some(("P".into(), true, false)),
                "{before}"
            );
        }
        for no in [
            "secrets P is not set; run ksproxy secrets set Q",
            "other: P is not set",
            "a\nb; the key alone was tried: P is not set",
            "credentials.: P is not set",
            "1P is not set",
            &format!("{} is not set", "P".repeat(129)),
        ] {
            assert_eq!(name(no), None, "{no:?}");
        }
    }

    #[test]
    fn a_line_that_only_looks_like_the_text_of_a_secret_that_is_not_set() {
        assert_eq!(
            not_set_name("secrets X is not set; run ksproxy secrets set X now"),
            None
        );
    }
}
