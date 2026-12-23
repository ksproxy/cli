//! The password values of a Kafka client file (`propertySecrets` of src/kinds/kafka/index.js): a .properties text as
//! Java reads it.

use ksp_base::js;

/// The text of a .properties file with its escapes read, as Java reads them.
fn unescaped(text: &str) -> String {
    let mut out: Vec<u16> = Vec::new();
    let mut rest = text;
    let push = |c: char, out: &mut Vec<u16>| out.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    while let Some(c) = rest.chars().next() {
        rest = rest.get(c.len_utf8()..).unwrap_or_default();
        let after = rest.chars().next();
        match after {
            // A backslash before a line end stays: it escapes nothing there.
            Some(after) if c == '\\' && !matches!(after, '\n' | '\r' | '\u{2028}' | '\u{2029}') => {
                rest = rest.get(after.len_utf8()..).unwrap_or_default();
                let unit = (after == 'u')
                    .then(|| rest.get(..4))
                    .flatten()
                    .filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
                    .and_then(|hex| u16::from_str_radix(hex, 16).ok());
                if let Some(unit) = unit {
                    out.push(unit);
                    rest = rest.get(4..).unwrap_or_default();
                } else {
                    let read = match after {
                        't' => '\t',
                        'n' => '\n',
                        'r' => '\r',
                        'f' => '\u{c}',
                        other => other,
                    };
                    push(read, &mut out);
                }
            }
            _ => push(c, &mut out),
        }
    }
    String::from_utf16_lossy(&out)
}

/// Whether a line goes on in the next one: it ends with an odd number of "\".
fn continued(line: &str) -> bool {
    (line.len() - line.trim_end_matches('\\').len()) % 2 == 1
}

/// The lines of a text, ended by "\r\n", "\r" or "\n".
fn split_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['\r', '\n']) {
        let (line, after) = rest.split_at(at);
        lines.push(line);
        rest = after
            .strip_prefix("\r\n")
            .or_else(|| after.get(1..))
            .unwrap_or_default();
    }
    lines.push(rest);
    lines
}

const BLANK: [char; 3] = [' ', '\t', '\u{c}'];

/// The key and the value as written: the key up to the first "=", ":" or blank that no "\" stands before.
fn split_property(line: &str) -> (&str, &str) {
    let mut chars = line.char_indices();
    let mut end = line.len();
    while let Some((at, c)) = chars.next() {
        if c == '\\' && chars.clone().next().is_some() {
            chars.next();
        } else if c == '\\' || c == '=' || c == ':' || BLANK.contains(&c) {
            end = at;
            break;
        }
    }
    let (key, rest) = line.split_at(end);
    let rest = rest.trim_start_matches(BLANK);
    let rest = rest.strip_prefix(['=', ':']).unwrap_or(rest);
    (key, rest.trim_start_matches(BLANK))
}

/// Each property as (key, value as written): comment lines left out, continued lines joined.
fn properties(text: &str) -> Vec<(String, String)> {
    let lines = split_lines(text);
    let start = |i: usize| lines.get(i).map_or("", |line| line.trim_start_matches(BLANK));
    let mut found = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let mut line = start(i).to_owned();
        i += 1;
        if line.is_empty() || line.starts_with(['#', '!']) {
            continue;
        }
        while continued(&line) {
            line.pop();
            line.push_str(start(i));
            i += 1;
        }
        let (key, value) = split_property(&line);
        found.push((unescaped(key), value.to_owned()));
    }
    found
}

const WORDS: [&str; 3] = ["password", "secret", "token"];

/// The length of `(?:password|secret|token)` in any case at the start of the text.
fn secret_word(text: &[u8]) -> Option<usize> {
    let starts = |word: &&str| {
        text.get(..word.len())
            .is_some_and(|t| t.eq_ignore_ascii_case(word.as_bytes()))
    };
    WORDS.iter().find(|word| starts(word)).map(|word| word.len())
}

/// The quoted value of `password\s*=\s*"..."` at the start of the text, and where the match ends.
fn quoted_at(text: &str) -> Option<(&str, usize)> {
    let after = text.get(secret_word(text.as_bytes())?..)?;
    let after = js::trim_start(after).strip_prefix('=')?;
    let after = js::trim_start(after).strip_prefix('"')?;
    let mut chars = after.char_indices();
    while let Some((at, c)) = chars.next() {
        if c == '"' {
            let found = after.get(..at).filter(|found| !found.is_empty())?;
            return Some((found, text.len() - after.len() + at + 1));
        }
        // A backslash takes the next character, which is no line end.
        if c == '\\' && matches!(chars.next(), None | Some((_, '\n' | '\r' | '\u{2028}' | '\u{2029}'))) {
            return None;
        }
    }
    None
}

/// Each quoted password of a JAAS line.
fn quoted(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(rest) = text.get(at..)
        && !rest.is_empty()
    {
        match quoted_at(rest) {
            Some((value, end)) => {
                found.push(value);
                at += end;
            }
            None => at += rest.chars().next().map_or(1, char::len_utf8),
        }
    }
    found
}

/// The password values of a client file: of the properties whose name holds password, secret or token, and each quoted
/// password of a JAAS line. Each as written and with its escapes read.
pub fn property_secrets(text: &str) -> Vec<String> {
    let all = properties(text);
    let mut values = Vec::new();
    for (key, value) in &all {
        let key = key.to_ascii_lowercase();
        if WORDS.iter().any(|word| key.contains(word)) {
            values.push(value.clone());
            values.push(unescaped(value));
        }
    }
    for (_, value) in &all {
        let read = unescaped(value);
        for found in quoted(&read) {
            values.push(found.to_owned());
            values.push(unescaped(found));
        }
    }
    let mut forms: Vec<String> = Vec::new();
    for value in values {
        let value = js::trim_end(&value);
        if !value.is_empty() && !forms.iter().any(|f| f == value) {
            forms.push(value.to_owned());
        }
    }
    forms
}
