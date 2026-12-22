//! What JavaScript does with text, numbers and objects, that Rust does otherwise. Every part uses these and writes no
//! own ones (plans: rust, section 4).

pub mod path;

mod errors;
pub use errors::{error_code, system_error};

use serde_json::{Map, Value};

/// `text.length`: UTF-16 units.
pub fn len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// `text.slice(start, end)`, in UTF-16 units. Half of a surrogate pair becomes U+FFFD: Rust text cannot hold it, and
/// Node writes U+FFFD for it too.
pub fn slice(text: &str, start: i64, end: Option<i64>) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let size = units.len() as i64;
    let place = |at: i64| if at < 0 { size.saturating_add(at).max(0) } else { at.min(size) } as usize;
    let (from, to) = (place(start), place(end.unwrap_or(size)));
    String::from_utf16_lossy(units.get(from..to).unwrap_or_default())
}

/// `\s` of a regular expression, and what `trim` takes away.
pub fn is_space(c: char) -> bool {
    matches!(c, '\t'..='\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// `\w` without the flags `u` and `i`.
pub fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `\d`.
pub fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
}

pub fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

pub fn trim_start(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

pub fn trim_end(text: &str) -> &str {
    text.trim_end_matches(is_space)
}

/// `toLowerCase()`.
pub fn lower(text: &str) -> String {
    text.to_lowercase()
}

/// `toUpperCase()`.
pub fn upper(text: &str) -> String {
    text.to_uppercase()
}

/// `String(number)`: how JavaScript and its JSON print a number.
pub fn number_text(number: f64) -> String {
    if number.is_nan() {
        return "NaN".into();
    }
    if number == 0.0 {
        return "0".into();
    }
    if number < 0.0 {
        return format!("-{}", number_text(-number));
    }
    if number.is_infinite() {
        return "Infinity".into();
    }
    // The shortest digits that give the number back, and the power of ten of the first one.
    let short = format!("{number:e}");
    let (mantissa, exponent) = short.split_once('e').unwrap_or((&short, "0"));
    let digits = mantissa.replace('.', "");
    let count = digits.len() as i32;
    // The place of the point, counted from the first digit.
    let point = exponent.parse::<i32>().unwrap_or(0) + 1;
    let zeros = |n: i32| "0".repeat(n.max(0) as usize);
    if count <= point && point <= 21 {
        format!("{digits}{}", zeros(point - count))
    } else if 0 < point && point <= 21 {
        let (whole, rest) = digits.split_at(point as usize);
        format!("{whole}.{rest}")
    } else if -6 < point && point <= 0 {
        format!("0.{}{digits}", zeros(-point))
    } else {
        let (first, rest) = digits.split_at(1);
        let dot = if rest.is_empty() { "" } else { "." };
        format!("{first}{dot}{rest}e{:+}", point - 1)
    }
}

/// `number.toFixed(1)` for a number from 0 to below 1e6.
pub fn to_fixed1(number: f64) -> String {
    // A number half way goes up in JavaScript and to the even digit in Rust. Only .25 and .75 are half way, and then 20
    // times the number is a whole odd number.
    let twenty = number * 20.0;
    if number.fract() * 4.0 % 1.0 == 0.0 && twenty % 2.0 == 1.0 {
        return format!("{:.1}", (twenty + 1.0) / 20.0);
    }
    // Adding zero turns -0 into 0, as toFixed prints it.
    format!("{:.1}", number + 0.0)
}

/// The object with its keys in the order that JavaScript gives: first the keys that are array indexes, by their number,
/// then the others as they were put in. Only this level.
pub fn object_order(object: Map<String, Value>) -> Map<String, Value> {
    let index = |key: &str| {
        let n: u32 = key.parse().ok()?;
        (n != u32::MAX && n.to_string() == key).then_some(n)
    };
    let (mut first, rest): (Vec<_>, Vec<_>) = object.into_iter().partition(|(key, _)| index(key).is_some());
    first.sort_by_key(|(key, _)| index(key));
    first.into_iter().chain(rest).collect()
}

/// `JSON.stringify(value)`: numbers as JavaScript prints them, keys in its order.
pub fn stringify(value: &Value) -> String {
    let mut out = String::new();
    write_json(&mut out, value, None);
    out
}

/// `JSON.stringify(value, null, 2)`.
pub fn stringify_pretty(value: &Value) -> String {
    let mut out = String::new();
    write_json(&mut out, value, Some(0));
    out
}

// `indent` is the number of spaces at the start of the line that the value stands on; None writes one line. The depth of
// a value is bounded by what serde_json reads (128), so the recursion is too.
fn write_json(out: &mut String, value: &Value, indent: Option<usize>) {
    match value {
        Value::Number(number) => {
            let number = number.as_f64().unwrap_or(f64::NAN);
            out.push_str(&if number.is_finite() {
                number_text(number)
            } else {
                "null".into()
            });
        }
        Value::Array(items) => {
            write_level(out, '[', ']', indent, items.iter().map(|item| (None, item)));
        }
        Value::Object(object) => {
            let index = |key: &str| {
                key.parse::<u32>()
                    .ok()
                    .filter(|n| *n != u32::MAX && n.to_string() == key)
            };
            let mut entries: Vec<_> = object.iter().collect();
            entries.sort_by_key(|(key, _)| index(key).map_or((true, 0), |n| (false, n)));
            write_level(
                out,
                '{',
                '}',
                indent,
                entries.into_iter().map(|(key, item)| (Some(key), item)),
            );
        }
        // null, true, false and a string are written by serde_json as JavaScript writes them.
        other => out.push_str(&other.to_string()),
    }
}

fn write_level<'a>(
    out: &mut String,
    open: char,
    close: char,
    indent: Option<usize>,
    items: impl Iterator<Item = (Option<&'a String>, &'a Value)>,
) {
    out.push(open);
    let inner = indent.map(|spaces| spaces + 2);
    let new_line = |out: &mut String, spaces: Option<usize>| {
        if let Some(spaces) = spaces {
            out.push('\n');
            out.extend(std::iter::repeat_n(' ', spaces));
        }
    };
    let mut any = false;
    for (key, item) in items {
        if any {
            out.push(',');
        }
        any = true;
        new_line(out, inner);
        if let Some(key) = key {
            out.push_str(&Value::from(key.as_str()).to_string());
            out.push_str(if inner.is_some() { ": " } else { ":" });
        }
        write_json(out, item, inner);
    }
    if any {
        new_line(out, indent);
    }
    out.push(close);
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `buffer.toString('base64')`.
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                char::from(BASE64[(n >> (18 - 6 * i)) as usize & 63])
            } else {
                '='
            });
        }
    }
    out
}

/// The bytes of base64 as Node writes it, with or without the `=`; None for any other character. Not the lenient
/// reading of `Buffer.from`: a caller that needs it compares `base64_encode` of the result.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut n, mut bits) = (Vec::new(), 0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        n = n << 6 | u32::try_from(BASE64.iter().position(|&b| b == c)?).ok()?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
        }
    }
    Some(out)
}

// Every byte that `keep` does not take becomes %XX, with capital letters.
fn percent(text: &str, keep: impl Fn(u8) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if keep(b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `encodeURIComponent`.
pub fn encode_uri_component(text: &str) -> String {
    percent(text, |b| b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b))
}

/// The text as `URLSearchParams` writes a name or a value: form text, a space being `+`.
pub fn encode_form(text: &str) -> String {
    percent(text, |b| b.is_ascii_alphanumeric() || b"*-._ ".contains(&b)).replace(' ', "+")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    fn texts(value: &Value) -> Vec<char> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_str().unwrap().chars().next().unwrap())
            .collect()
    }

    fn all(of: impl Fn(char) -> bool) -> Vec<char> {
        (0..=0x10ffff).filter_map(char::from_u32).filter(|&c| of(c)).collect()
    }

    #[test]
    fn classes_are_those_of_node() {
        let want = table(include_str!("../tests/data/js-classes.json"));
        assert_eq!(all(is_space), texts(&want["space"]));
        assert_eq!(all(is_word), texts(&want["word"]));
        assert_eq!(all(is_digit), texts(&want["digit"]));
        assert_eq!(all(|c| trim(&format!("{c}a{c}")) == "a"), texts(&want["trimmed"]));
    }

    #[test]
    fn trim_takes_one_side_at_a_time() {
        assert_eq!(trim_start("\u{feff} a b \n"), "a b \n");
        assert_eq!(trim_end("\u{feff} a b \n"), "\u{feff} a b");
        assert_eq!(trim("\u{85}a\u{85}"), "\u{85}a\u{85}");
        assert_eq!(trim("  "), "");
    }

    #[test]
    fn case_is_that_of_node() {
        let want = table(include_str!("../tests/data/js-case.json"));
        for (name, port) in [("lower", lower as fn(&str) -> String), ("upper", upper)] {
            let changed: std::collections::BTreeMap<&str, &str> = want[name]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| (p[0].as_str().unwrap(), p[1].as_str().unwrap()))
                .collect();
            for c in all(|_| true) {
                let c = c.to_string();
                assert_eq!(
                    port(&c),
                    *changed.get(c.as_str()).unwrap_or(&c.as_str()),
                    "{name} of {:?}",
                    c
                );
            }
        }
        for word in want["words"].as_array().unwrap() {
            let text = word[0].as_str().unwrap();
            assert_eq!(lower(text), word[1].as_str().unwrap(), "lower of {text}");
            assert_eq!(upper(text), word[2].as_str().unwrap(), "upper of {text}");
        }
    }

    #[test]
    fn numbers_print_as_in_node() {
        for row in table(include_str!("../tests/data/js-numbers.json")).as_array().unwrap() {
            let number = f64::from_bits(u64::from_str_radix(row[0].as_str().unwrap(), 16).unwrap());
            assert_eq!(number_text(number), row[1].as_str().unwrap(), "{}", row[0]);
            if let Some(fixed) = row[2].as_str() {
                assert_eq!(to_fixed1(number), fixed, "toFixed of {number}");
            }
        }
    }

    #[test]
    fn keys_are_in_the_order_of_node() {
        for row in table(include_str!("../tests/data/js-keys.json")).as_array().unwrap() {
            let object: Map<String, Value> = row[0]
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
                .map(|(i, k)| (k.as_str().unwrap().to_owned(), i.into()))
                .collect();
            let keys: Vec<Value> = object_order(object.clone()).keys().map(|k| k.as_str().into()).collect();
            assert_eq!(Value::from(keys), row[1]);
            for (key, value) in object_order(object.clone()) {
                assert_eq!(object[&key], value);
            }
        }
    }

    #[test]
    fn length_and_slice_count_as_node() {
        assert_eq!(len("a😀é"), 4);
        for row in table(include_str!("../tests/data/js-slices.json")).as_array().unwrap() {
            let got = slice(row[0].as_str().unwrap(), row[1].as_i64().unwrap(), row[2].as_i64());
            assert_eq!(got, row[3].as_str().unwrap(), "{row}");
            assert_eq!(len(&got) as u64, row[4].as_u64().unwrap(), "{row}");
        }
    }

    #[test]
    fn percent_and_form_encoding_are_those_of_node() {
        for row in table(include_str!("../tests/data/js-encodings.json"))
            .as_array()
            .unwrap()
        {
            let text = row[0].as_str().unwrap();
            assert_eq!(encode_uri_component(text), row[1].as_str().unwrap(), "{text:?}");
            assert_eq!(encode_form(text), row[2].as_str().unwrap(), "{text:?}");
            assert_eq!(base64_encode(text.as_bytes()), row[3].as_str().unwrap(), "{text:?}");
            assert_eq!(base64_decode(row[3].as_str().unwrap()).unwrap(), text.as_bytes());
        }
        assert_eq!(base64_decode("ab!d"), None);
    }

    #[test]
    fn json_is_written_as_node_writes_it() {
        for row in table(include_str!("../tests/data/js-json.json")).as_array().unwrap() {
            let value: Value = serde_json::from_str(row[0].as_str().unwrap()).unwrap();
            assert_eq!(stringify(&value), row[1].as_str().unwrap());
            assert_eq!(stringify_pretty(&value), row[2].as_str().unwrap());
        }
        // A number that a file writes with a fraction of zero is a whole number to JavaScript.
        assert_eq!(
            stringify(&serde_json::from_str::<Value>("[1.0, -0.0, 1e2]").unwrap()),
            "[1,0,100]"
        );
    }
}
