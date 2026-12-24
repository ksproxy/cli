//! src/json-place.js: where a text stops being valid JSON, and where a key stands twice. The answer is numbers, never
//! text of the file, which can hold a secret.

use crate::js;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashSet;

/// A place in a text, both counted from 1. The column counts UTF-16 units, a tab as one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub line: usize,
    pub column: usize,
}

/// The second place of a key that stands twice; `parent` is None for the outermost object and for a deep one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repeated {
    pub deep: bool,
    pub parent: Option<String>,
    pub key: String,
    pub place: Place,
}

/// The place where the text stops being valid JSON, or None. No depth overflows.
pub fn json_error_place(text: &str) -> Option<Place> {
    let index = scan_text(text.as_bytes(), |_, _, _| {}, |_| {}).err()?;
    Some(place_of(text, index))
}

/// The first key of a valid JSON document that stands a second time in one object, at any depth. `parent` is given for
/// an object directly under a key of the outermost one that `inside` names; for any other object that is not the
/// outermost one, `deep` is set.
pub fn repeated_key(text: &str, inside: &[&str]) -> Option<Repeated> {
    // The keys seen so far of the open object at each depth.
    let seen: RefCell<Vec<HashSet<String>>> = RefCell::default();
    let mut parent = String::new();
    let mut found = None;
    let on_key = |depth: usize, start: usize, end: usize| {
        if found.is_some() {
            return;
        }
        // Two spellings of one key, with and without an escape, are the same key.
        let Some(Ok(Value::String(key))) = text.get(start..end).map(js::parse_lossy) else {
            return;
        };
        let mut seen = seen.borrow_mut();
        if seen.get_mut(depth).is_some_and(|keys| !keys.insert(key.clone())) {
            let under = depth == 2 && inside.contains(&parent.as_str());
            found = Some(Repeated {
                deep: depth != 1 && !under,
                parent: under.then(|| parent.clone()),
                key: key.clone(),
                place: place_of(text, start),
            });
        }
        if depth == 1 {
            parent = key;
        }
    };
    let on_open = |depth: usize| {
        let mut seen = seen.borrow_mut();
        if seen.len() <= depth {
            seen.resize_with(depth + 1, HashSet::new);
        }
        if let Some(keys) = seen.get_mut(depth) {
            keys.clear();
        }
    };
    let _ = scan_text(text.as_bytes(), on_key, on_open);
    found
}

// The scan reads bytes: only ASCII decides, and any other character stops it at its first byte. An error is the index of
// the first byte that cannot continue a valid document, the length of the text when it ends too early.

fn skip_space(text: &[u8], mut at: usize) -> usize {
    while matches!(text.get(at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
        at += 1;
    }
    at
}

// The end of the string that starts at the quote at `from`.
fn scan_string(text: &[u8], from: usize) -> Result<usize, usize> {
    let mut at = from + 1;
    loop {
        match text.get(at) {
            None | Some(0..b' ') => return Err(at),
            Some(b'"') => return Ok(at + 1),
            Some(b'\\') => match text.get(at + 1) {
                Some(b'u') => {
                    if let Some(k) = (2..6).find(|k| !text.get(at + k).is_some_and(u8::is_ascii_hexdigit)) {
                        return Err(at + k);
                    }
                    at += 6;
                }
                Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => at += 2,
                _ => return Err(at + 1),
            },
            Some(_) => at += 1,
        }
    }
}

fn scan_digits(text: &[u8], mut at: usize) -> Result<usize, usize> {
    if !text.get(at).is_some_and(u8::is_ascii_digit) {
        return Err(at);
    }
    while text.get(at).is_some_and(u8::is_ascii_digit) {
        at += 1;
    }
    Ok(at)
}

fn scan_number(text: &[u8], from: usize) -> Result<usize, usize> {
    let mut at = if text.get(from) == Some(&b'-') { from + 1 } else { from };
    at = if text.get(at) == Some(&b'0') {
        at + 1
    } else {
        scan_digits(text, at)?
    };
    if text.get(at) == Some(&b'.') {
        at = scan_digits(text, at + 1)?;
    }
    if matches!(text.get(at), Some(b'e' | b'E')) {
        at += 1;
        if matches!(text.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        at = scan_digits(text, at)?;
    }
    Ok(at)
}

// The end of a value that is not a container.
fn scan_simple(text: &[u8], at: usize) -> Result<usize, usize> {
    let word: &[u8] = match text.get(at) {
        Some(b'"') => return scan_string(text, at),
        Some(b'-' | b'0'..=b'9') => return scan_number(text, at),
        Some(b't') => b"true",
        Some(b'f') => b"false",
        Some(b'n') => b"null",
        _ => return Err(at),
    };
    match word.iter().enumerate().find(|&(k, c)| text.get(at + k) != Some(c)) {
        Some((k, _)) => Err(at + k),
        None => Ok(at + word.len()),
    }
}

// Containers are kept on a stack, so that no depth can overflow. `on_key` gets each key: how deep its object is, 1 for
// the outermost one, and where the text of the key, with its quotes, starts and ends. `on_open` gets the depth of each
// container that has something in it, before its first key.
fn scan_text(
    text: &[u8],
    mut on_key: impl FnMut(usize, usize, usize),
    mut on_open: impl FnMut(usize),
) -> Result<(), usize> {
    let mut closers = Vec::new();
    let mut i = 0;
    let mut want_key = false;
    loop {
        i = skip_space(text, i);
        if want_key {
            if text.get(i) != Some(&b'"') {
                return Err(i);
            }
            let end = scan_string(text, i)?;
            on_key(closers.len(), i, end);
            i = skip_space(text, end);
            if text.get(i) != Some(&b':') {
                return Err(i);
            }
            i += 1;
            want_key = false;
            continue;
        }
        if let Some(&c @ (b'{' | b'[')) = text.get(i) {
            let closer = if c == b'{' { b'}' } else { b']' };
            let inner = skip_space(text, i + 1);
            if text.get(inner) == Some(&closer) {
                i = inner + 1;
            } else {
                closers.push(closer);
                on_open(closers.len());
                i += 1;
                want_key = c == b'{';
                continue;
            }
        } else {
            i = scan_simple(text, i)?;
        }
        // A value has ended: close containers, or go on after a comma.
        loop {
            i = skip_space(text, i);
            let Some(&closer) = closers.last() else {
                return if i < text.len() { Err(i) } else { Ok(()) };
            };
            match text.get(i) {
                Some(&c) if c == closer => {
                    closers.pop();
                    i += 1;
                }
                Some(b',') => {
                    want_key = closer == b'}';
                    i += 1;
                    break;
                }
                _ => return Err(i),
            }
        }
    }
}

// A line ends at a line feed, at a carriage return and line feed together, or at a carriage return alone.
fn place_of(text: &str, index: usize) -> Place {
    let bytes = text.as_bytes();
    let (mut line, mut start) = (1, 0);
    for (at, &c) in bytes.iter().enumerate().take(index) {
        if c == b'\n' || (c == b'\r' && bytes.get(at + 1) != Some(&b'\n')) {
            (line, start) = (line + 1, at + 1);
        }
    }
    let column = text.get(start..index).map_or(0, js::len) + 1;
    Place { line, column }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers;
    use serde_json::json;

    fn text(a: &Value) -> Result<&str, &'static str> {
        a.as_str().ok_or("not text")
    }

    #[test]
    fn json_error_place_answers_as_node() {
        answers::check("json-place", "jsonErrorPlace", |a| {
            Ok(json_error_place(text(&a[0])?).map_or(Value::Null, |p| json!({"line": p.line, "column": p.column})))
        });
    }

    #[test]
    fn repeated_key_answers_as_node() {
        answers::check("json-place", "repeatedKey", |a| {
            let inside: Vec<&str> = a[1]
                .as_array()
                .ok_or("no list")?
                .iter()
                .filter_map(Value::as_str)
                .collect();
            Ok(repeated_key(text(&a[0])?, &inside).map_or(Value::Null, |r| {
                let mut found =
                    json!({"parent": r.parent, "key": r.key, "line": r.place.line, "column": r.place.column});
                if r.deep {
                    found = json!({"deep": true, "key": r.key, "line": r.place.line, "column": r.place.column});
                }
                found
            }))
        });
    }

    const DEEP: usize = 200_000;

    // test/json-place.test.js: a text nested 200,000 deep does not throw
    #[test]
    fn a_deep_text_does_not_overflow() {
        assert_eq!(json_error_place(&("[".repeat(DEEP) + &"]".repeat(DEEP))), None);
        assert_eq!(
            json_error_place(&"[".repeat(DEEP)),
            Some(Place {
                line: 1,
                column: DEEP + 1
            })
        );
        assert_eq!(
            json_error_place(&("{\"a\":".repeat(DEEP) + "x")),
            Some(Place {
                line: 1,
                column: 5 * DEEP + 1
            })
        );
    }

    // test/json-place.test.js: repeatedKey goes through a text nested 200,000 deep and through one with 200,000 keys
    #[test]
    fn repeated_key_goes_through_deep_and_wide_texts() {
        let found = |parent: Option<&str>, key: &str, line, column| {
            Some(Repeated {
                deep: false,
                parent: parent.map(Into::into),
                key: key.into(),
                place: Place { line, column },
            })
        };
        for nested in [
            "[".repeat(DEEP) + &"]".repeat(DEEP),
            "{\"x\":".repeat(DEEP) + "1" + &"}".repeat(DEEP),
        ] {
            assert_eq!(repeated_key(&nested, &["x"]), None);
            let twice = format!("{{\"x\": {{\"a\": {nested},\n\"a\": 1}}}}");
            assert_eq!(repeated_key(&twice, &["x"]), found(Some("x"), "a", 2, 1));
        }
        let many: Vec<String> = (0..DEEP).map(|i| format!("\"k{i}\": {i}")).collect();
        let many = many.join(",");
        assert_eq!(repeated_key(&format!("{{{many}}}"), &["x"]), None);
        assert_eq!(
            repeated_key(&format!("{{{many},\n\"k7\": 1}}"), &["x"]),
            found(None, "k7", 2, 1)
        );
        assert_eq!(
            repeated_key(&format!("{{\"x\": {{{many},\n\"k7\": 1}}}}"), &["x"]),
            found(Some("x"), "k7", 2, 1)
        );
    }

    // test/json-place.test.js: repeatedKey gives the second place of a key that stands twice in any other object
    #[test]
    fn repeated_key_looks_at_every_object() {
        let deeper = |key: &str, line, column| {
            Some(Repeated {
                deep: true,
                parent: None,
                key: key.into(),
                place: Place { line, column },
            })
        };
        for (text, found) in [
            (r#"{"a": {"b": 1, "b": 2}}"#, deeper("b", 1, 16)),
            (r#"{"x": {"x": {"a": 1, "a": 2}}}"#, deeper("a", 1, 22)),
            (r#"{"x": [{"a": 1, "a": 2}]}"#, deeper("a", 1, 17)),
            (r#"[{"a": 1, "a": 2}]"#, deeper("a", 1, 11)),
            (r#"[[{"a": 1, "a": 2}], {"x": {"a": 1, "a": 2}}]"#, deeper("a", 1, 12)),
            (
                "{\"y\": {\"a\": [{\"b\": 1}, {\"b\": 2,\n\"b\": 3}]}}",
                deeper("b", 2, 1),
            ),
        ] {
            assert_eq!(repeated_key(text, &["x", "z"]), found, "{text}");
        }
        for text in [r#"[{"a": 1}, {"a": 1}]"#, r#"{"a": [{"a": {"a": 1}}, {"a": 2}]}"#] {
            assert_eq!(repeated_key(text, &["x", "z"]), None, "{text}");
        }
    }

    // test/json-place.test.js: repeatedKey never throws for a text that is not JSON
    #[test]
    fn a_text_cut_anywhere_does_not_panic() {
        let whole = "{\"x\": {\"a\": 1, \"\\u0061\": [tru]}, \"é\\u00e9 😀\": 1}";
        for (end, _) in whole.char_indices() {
            repeated_key(&whole[..end], &["x"]);
            json_error_place(&whole[..end]);
        }
        assert_eq!(json_error_place("[\"\\é\"]"), Some(Place { line: 1, column: 4 }));
        assert_eq!(json_error_place("\"\\u12é\""), Some(Place { line: 1, column: 6 }));
    }

    // The key with half a pair is a key all the same: what stands under it is not under the key before it.
    #[test]
    fn a_key_that_rust_cannot_hold_is_still_the_parent() {
        let found = repeated_key(r#"{"a":1,"\ud800":{"x":1,"x":2}}"#, &["a"]);
        assert_eq!(found.map(|r| (r.deep, r.parent)), Some((true, None)));
        assert_eq!(
            repeated_key(r#"{"\ud800":1,"\ud800":2}"#, &[]).map(|r| r.key),
            Some("\u{fffd}".into())
        );
    }
}
