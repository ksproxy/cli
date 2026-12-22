//! The small functions of src/credentials.js about references, which several parts use. A reference is the name of a
//! variable, or for a source of `credentials` a text with a space: `secret NAME`, `env NAME`, `file (...)`.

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

#[cfg(test)]
mod tests {
    use super::*;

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
}
