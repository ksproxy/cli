//! What JavaScript does with text, numbers and objects, that Rust does otherwise. Every part uses these and writes no
//! own ones (plans: rust, section 4).

// The one place for what clippy.toml disallows elsewhere.
#![allow(clippy::disallowed_methods)]

pub mod path;
pub mod url;

mod marks;

mod errors;
pub use errors::{error_code, system_error};

use serde_json::{Map, Value};
use std::cmp::Ordering;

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

/// `text.trim()`.
pub fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `text.trimStart()`.
pub fn trim_start(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

/// `text.trimEnd()`.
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
    // The shortest digits that give the number back, and where the point stands, counted from the first digit. They are
    // taken from the text of serde_json: where two are as short, it takes the one that Node takes, `{:e}` not always.
    let (digits, point) = shortest(&Value::from(number).to_string());
    let count = digits.len() as i32;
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

// The significant digits of a positive number as serde_json writes it ("0.001", "150.0", "1.5e-7"), and the place of
// the point.
fn shortest(text: &str) -> (String, i32) {
    let (mantissa, exponent) = text.split_once('e').unwrap_or((text, "0"));
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all = format!("{whole}{fraction}");
    let leading = all.len() - all.trim_start_matches('0').len();
    let point = whole.len() as i32 - leading as i32 + exponent.parse::<i32>().unwrap_or(0);
    (all.trim_matches('0').to_owned(), point)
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

/// A text that is no JSON that ksproxy reads. It holds nothing of the text, which can hold a secret; `json_place`
/// says where the text is wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotJson;

impl std::fmt::Display for NotJson {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("not valid JSON")
    }
}

/// `parse`, with half a surrogate pair read as U+FFFD: for a file of ksproxy itself that must be read although
/// JavaScript wrote such a text into it (the session).
pub fn parse_lossy(text: &str) -> Result<Value, NotJson> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // The code of "\uXXXX" at the start of a text.
    let code = |text: &str| u32::from_str_radix(text.strip_prefix("\\u")?.get(..4)?, 16).ok();
    while let Some(at) = rest.find('\\') {
        let (before, escape) = rest.split_at(at);
        out.push_str(before);
        let paired = matches!(code(escape), Some(0xd800..0xdc00))
            && matches!(escape.get(6..).and_then(code), Some(0xdc00..0xe000));
        let (copy, length) = if paired {
            (None, 12)
        } else if matches!(code(escape), Some(0xd800..0xe000)) {
            (Some("\\ufffd"), 6)
        } else {
            // Another escape, "\\\\" among them, stays as it is.
            (None, 1 + escape.chars().nth(1).map_or(0, char::len_utf8))
        };
        let (taken, after) = escape.split_at_checked(length).unwrap_or((escape, ""));
        out.push_str(copy.unwrap_or(taken));
        rest = after;
    }
    out.push_str(rest);
    parse(&out)
}

/// `JSON.parse(text)`. Data from outside is read with this only: each number has one form, decided on its value (a
/// whole number up to 2^53 is an integer, also for `1.0`, `1e0` and `-0`, everything else an f64), so that `==`,
/// `as_u64` and printing are right by themselves; the keys of every object are in the order that Node gives them, and
/// of two equal keys the last value stands in the first one's place. Refused where Node reads on: a number that no f64
/// holds (`1e400`), 128 levels of arrays and objects or more, and half a surrogate pair.
pub fn parse(text: &str) -> Result<Value, NotJson> {
    // serde_json stops at 128 levels, so that neither it nor what walks the value can run out of stack.
    let mut value: Value = serde_json::from_str(text).map_err(|_| NotJson)?;
    one_form(&mut value);
    Ok(value)
}

/// A number as `parse` gives it, for one that is made here. NaN and the infinities are null, as JSON writes them.
pub fn number(number: f64) -> Value {
    const EXACT: f64 = 9_007_199_254_740_992.0;
    if number.fract() == 0.0 && number.abs() <= EXACT {
        return Value::from(number as i64);
    }
    serde_json::Number::from_f64(number).map_or(Value::Null, Value::Number)
}

/// A text as JavaScript holds it, in UTF-16 units, for code that reads it unit by unit: `slice` of a `&str` reads
/// the text from the start each time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Units(Vec<u16>);

impl Units {
    /// The value with nothing set, or made from what is given.
    pub fn new(text: &str) -> Self {
        Units(text.encode_utf16().collect())
    }

    /// `length`: the number of units.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there is no unit.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The unit at the index.
    pub fn at(&self, index: usize) -> Option<u16> {
        self.0.get(index).copied()
    }

    /// The units from `start` to `end`, both clamped.
    pub fn slice(&self, start: usize, end: usize) -> &[u16] {
        let end = end.min(self.len());
        self.0.get(start.min(end)..end).unwrap_or_default()
    }

    /// The units from `start` to `end` as text; half of a pair becomes U+FFFD.
    pub fn text(&self, start: usize, end: usize) -> String {
        String::from_utf16_lossy(self.slice(start, end))
    }

    /// `text.indexOf(needle, from)`.
    pub fn index_of(&self, needle: &str, from: usize) -> Option<usize> {
        let needle: Vec<u16> = needle.encode_utf16().collect();
        let from = from.min(self.len());
        if needle.is_empty() {
            return Some(from);
        }
        let rest = self.0.get(from..)?;
        rest.windows(needle.len())
            .position(|window| window == needle)
            .map(|at| from + at)
    }
}

/// `text.split(/\s+/)`: with an empty piece for white space at the start or the end.
pub fn split_space(text: &str) -> Vec<&str> {
    let pieces: Vec<&str> = text.split(is_space).collect();
    let last = pieces.len() - 1;
    let kept = pieces
        .into_iter()
        .enumerate()
        .filter(|(i, piece)| *i == 0 || *i == last || !piece.is_empty());
    kept.map(|(_, piece)| piece).collect()
}

/// `text.padStart(width, fill)`, the width in UTF-16 units.
pub fn pad_start(text: &str, width: usize, fill: &str) -> String {
    format!("{}{text}", padding(text, width, fill))
}

/// `text.padEnd(width, fill)`.
pub fn pad_end(text: &str, width: usize, fill: &str) -> String {
    format!("{text}{}", padding(text, width, fill))
}

/// The order of `sort()` without a function: by UTF-16 units, so U+FF01 comes after an emoji.
pub fn compare_units(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// Upper case for the ASCII letters only, as `replace(/[a-z]/g, ...)`.
pub fn ascii_upper(text: &str) -> String {
    text.to_ascii_uppercase()
}

/// `\p{Mn}`.
pub fn is_nonspacing_mark(c: char) -> bool {
    in_ranges(marks::NONSPACING, c)
}

/// `\p{Me}`.
pub fn is_enclosing_mark(c: char) -> bool {
    in_ranges(marks::ENCLOSING, c)
}

/// `String(value)` of a value that may come from a file or an agent: None where it throws, for an object with a key
/// "toString" of its own, which is no function (also inside a list).
pub fn try_to_text(value: &Value) -> Option<String> {
    fn throws(value: &Value) -> bool {
        match value {
            Value::Object(object) => object.contains_key("toString"),
            Value::Array(items) => items.iter().any(throws),
            _ => false,
        }
    }
    (!throws(value)).then(|| to_text(value))
}

/// `String(value)`, for a value that is known not to throw (see `try_to_text`).
pub fn to_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.as_f64().map_or_else(|| "NaN".into(), number_text),
        // In a list, null is written as nothing.
        Value::Array(items) => {
            let one = |item: &Value| if item.is_null() { String::new() } else { to_text(item) };
            items.iter().map(one).collect::<Vec<_>>().join(",")
        }
        Value::Object(_) => "[object Object]".into(),
        Value::Null => "null".into(),
        Value::Bool(flag) => flag.to_string(),
    }
}

/// Whether JavaScript takes the value as true.
pub fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

// What padStart and padEnd add: `fill` over and over, cut to the units that are missing.
fn padding(text: &str, width: usize, fill: &str) -> String {
    let missing = width.saturating_sub(len(text));
    let unit: Vec<u16> = fill.encode_utf16().collect();
    String::from_utf16_lossy(&unit.iter().copied().cycle().take(missing).collect::<Vec<_>>())
}

fn in_ranges(ranges: &[(u32, u32)], c: char) -> bool {
    let c = u32::from(c);
    let after = ranges.partition_point(|&(first, _)| first <= c);
    after
        .checked_sub(1)
        .and_then(|at| ranges.get(at))
        .is_some_and(|&(_, last)| c <= last)
}

// Each number and each object of a value that was just read, in place: a log of many lines is read with this.
fn one_form(value: &mut Value) {
    match value {
        Value::Number(read) => *value = read.as_f64().map_or(Value::Null, number),
        Value::Array(items) => items.iter_mut().for_each(one_form),
        // preserve_order gives of two equal keys the last value in the place of the first, as Node does.
        Value::Object(object) => {
            object.values_mut().for_each(one_form);
            // Only a key that starts with a digit can be an array index, which JavaScript puts first.
            if object
                .keys()
                .any(|key| key.as_bytes().first().is_some_and(u8::is_ascii_digit))
            {
                *object = object_order(std::mem::take(object));
            }
        }
        _ => {}
    }
}

/// `JSON.stringify(value)`: numbers as JavaScript prints them, keys in its order. A `Value` is written with this only,
/// never with `{}` or `to_string()`, which print numbers as Rust does.
///
/// It calls itself once for each level. What `parse` read has fewer than 128; a value that is built in Rust from data
/// goes through `shared::too_deep` first.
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

/// `Buffer.from(text, 'base64')`: it reads up to the first "=", passes over every sign that is none of base64 (both
/// alphabets), and leaves out a last group of one sign.
pub fn base64_decode(text: &str) -> Vec<u8> {
    let (mut out, mut n, mut bits) = (Vec::new(), 0u32, 0);
    for c in text.bytes().take_while(|&c| c != b'=') {
        let value = match c {
            b'-' => Some(62),
            b'_' => Some(63),
            _ => BASE64.iter().position(|&b| b == c),
        };
        let Some(value) = value.and_then(|v| u32::try_from(v).ok()) else {
            continue;
        };
        n = n << 6 | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
        }
    }
    out
}

/// Whether the text is base64 as Node writes it (`isBase64` of src/vault.js): decoded and written again, it is the same.
pub fn is_base64(text: &str) -> bool {
    base64_encode(&base64_decode(text)) == text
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
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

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
            assert_eq!(base64_decode(row[3].as_str().unwrap()), text.as_bytes());
        }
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

    #[test]
    fn a_tie_in_the_last_digit_is_broken_as_node_breaks_it() {
        for row in table(include_str!("../tests/data/js-numbers-more.json"))
            .as_array()
            .unwrap()
        {
            let number = f64::from_bits(u64::from_str_radix(row[0].as_str().unwrap(), 16).unwrap());
            assert_eq!(number_text(number), row[1].as_str().unwrap(), "{}", row[0]);
        }
    }

    #[test]
    fn what_is_read_is_what_node_reads() {
        for row in table(include_str!("../tests/data/js-parse.json")).as_array().unwrap() {
            let text = row[0].as_str().unwrap();
            assert_eq!(stringify(&parse(text).unwrap()), row[1].as_str().unwrap(), "{text}");
        }
    }

    // Objects written as text, with keys that JavaScript puts first and keys that only look like them, some twice.
    fn drawn_object(next: &mut impl FnMut(usize) -> usize, depth: usize, keys: usize, out: &mut String) {
        const KEYS: [&str; 27] = [
            "0",
            "00",
            "1",
            "01",
            "2",
            "9",
            "10",
            "1e3",
            "-1",
            "-0",
            "+1",
            "1.0",
            " 1",
            "1 ",
            "1a",
            "a1",
            "a",
            "b",
            "z",
            "",
            "4294967293",
            "4294967294",
            "4294967295",
            "4294967296",
            "99999999999999999999",
            "__proto__",
            "\u{e9}",
        ];
        const VALUES: [&str; 12] = [
            "0",
            "1",
            "1.0",
            "-0",
            "1e2",
            "1.5",
            "9007199254740993",
            "true",
            "null",
            "\"\"",
            "\"a\"",
            "[]",
        ];
        out.push('{');
        for i in 0..keys {
            if i > 0 {
                out.push(',');
            }
            let key = match next(4) {
                0 => next(20_000).to_string(),
                _ => KEYS[next(KEYS.len())].to_owned(),
            };
            out.push_str(&stringify(&Value::from(key)));
            out.push(':');
            match next(10) {
                0 if depth < 4 => {
                    let keys = next(6);
                    drawn_object(next, depth + 1, keys, out);
                }
                1 if depth < 4 => {
                    out.push('[');
                    let keys = next(5);
                    drawn_object(next, depth + 1, keys, out);
                    out.push_str(",2]");
                }
                _ => out.push_str(VALUES[next(VALUES.len())]),
            }
        }
        out.push('}');
    }

    #[test]
    fn what_is_read_keeps_the_order_of_node_for_objects_made_at_random() {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % below as u64) as usize
        };
        let texts: Vec<String> = (0..100_000)
            .map(|i| {
                let keys = if i % 20_000 == 0 { 10_000 } else { next(9) };
                let mut text = String::new();
                drawn_object(&mut next, 0, keys, &mut text);
                text
            })
            .collect();
        let dir = std::env::temp_dir().join(format!("ksp-js-order-{}", tmp_names::tag()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str| dir.join(name).to_str().unwrap().to_owned();
        std::fs::write(file("in"), texts.join("\n")).unwrap();
        let script = "const fs = require('fs'); const [from, to] = process.argv.slice(1); \
            fs.writeFileSync(to, fs.readFileSync(from, 'utf8').split('\\n').map((t) => JSON.stringify(JSON.parse(t))).join('\\n'));";
        let env = crate::Env::from_process();
        let args = ["-e", script, &file("in"), &file("out")];
        let ran = crate::exec::run_sync("node", &args, &env, std::time::Duration::from_secs(300));
        assert_eq!(ran.unwrap().0, Some(0), "node");
        let node = std::fs::read_to_string(file("out")).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        let node: Vec<&str> = node.split('\n').collect();
        assert_eq!(node.len(), texts.len());
        for (text, want) in texts.iter().zip(node) {
            assert_eq!(stringify(&parse(text).unwrap()), want, "{}", slice(text, 0, Some(500)));
        }
    }

    #[test]
    fn each_number_has_one_form() {
        let read = |text| parse(text).unwrap();
        for same in ["1", "1.0", "1e0", "10e-1"] {
            assert_eq!(read(same), Value::from(1), "{same}");
        }
        assert_eq!(read(r#"{"level":1.0}"#), read(r#"{"level":1}"#));
        assert_eq!(read("5432.0").as_u64(), Some(5432));
        assert_eq!(read("-0.0"), Value::from(0));
        assert_eq!(read("-3.0").as_i64(), Some(-3));
        assert_eq!(read("1.5").as_f64(), Some(1.5));
        assert!(read("9007199254740993").as_u64() == Some(9_007_199_254_740_992));
        assert!(read("1e300").is_f64());
        assert_eq!(number(3.0), Value::from(3));
        assert_eq!(number(f64::NAN), Value::Null);
        // Node reads Infinity; a number that no f64 holds is refused here.
        assert_eq!(parse("1e400"), Err(NotJson));
    }

    #[test]
    fn what_is_no_json_is_refused_at_any_depth() {
        for text in ["", "{", "1.", "\u{feff}{}", "\"\\ud800\"", "[1,]", "{a:1}"] {
            assert_eq!(parse(text), Err(NotJson), "{text:?}");
        }
        assert!(parse(&("[".repeat(127) + &"]".repeat(127))).is_ok());
        for levels in [128, 200_000] {
            assert_eq!(parse(&("[".repeat(levels) + &"]".repeat(levels))), Err(NotJson));
            assert_eq!(parse(&"{\"a\":".repeat(levels)), Err(NotJson));
        }
        assert_eq!(NotJson.to_string(), "not valid JSON");
    }

    fn units_table() -> Value {
        table(include_str!("../tests/data/js-units.json"))
    }

    fn strings(value: &Value) -> Vec<&str> {
        value.as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect()
    }

    #[test]
    fn split_pad_and_sort_are_those_of_node() {
        for row in units_table()["split"].as_array().unwrap() {
            assert_eq!(split_space(row[0].as_str().unwrap()), strings(&row[1]), "{row}");
        }
        for row in units_table()["pad"].as_array().unwrap() {
            let (text, width, fill) = (
                row[0].as_str().unwrap(),
                row[1].as_u64().unwrap() as usize,
                row[2].as_str().unwrap(),
            );
            assert_eq!(pad_start(text, width, fill), row[3].as_str().unwrap(), "{row}");
            assert_eq!(pad_end(text, width, fill), row[4].as_str().unwrap(), "{row}");
        }
        let table = units_table();
        let mut sorted = strings(&table["sorted"]);
        sorted.reverse();
        sorted.sort_by(|a, b| compare_units(a, b));
        assert_eq!(sorted, strings(&table["sorted"]));
        assert_eq!(compare_units("\u{ff01}", "😀"), std::cmp::Ordering::Greater);
        assert_eq!(ascii_upper("get é ß"), "GET é ß");
    }

    #[test]
    fn units_are_read_one_by_one() {
        let units = Units::new("a😀bab");
        assert_eq!(units.len(), 6);
        assert!(!units.is_empty());
        assert_eq!(units.at(0), Some(u16::from(b'a')));
        assert_eq!(units.at(1), Some(0xd83d));
        assert_eq!(units.at(6), None);
        assert_eq!(units.slice(3, 5), "ba".encode_utf16().collect::<Vec<_>>());
        assert_eq!(units.slice(4, 99).len(), 2);
        assert!(units.slice(5, 2).is_empty());
        assert_eq!(units.text(1, 3), "😀");
        assert_eq!(units.text(1, 2), "\u{fffd}");
        assert_eq!(units.index_of("ab", 0), Some(4));
        assert_eq!(units.index_of("b", 4), Some(5));
        assert_eq!(units.index_of("x", 0), None);
        assert_eq!(units.index_of("", 99), Some(6));
    }

    #[test]
    fn marks_are_those_of_node() {
        let marks = table(include_str!("../tests/data/js-marks.json"));
        for (name, is) in [
            ("mn", is_nonspacing_mark as fn(char) -> bool),
            ("me", is_enclosing_mark),
        ] {
            let ranges: Vec<(u64, u64)> = marks[name]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| (r[0].as_u64().unwrap(), r[1].as_u64().unwrap()))
                .collect();
            let want = all(|c| ranges.iter().any(|&(a, b)| (a..=b).contains(&u64::from(u32::from(c)))));
            assert_eq!(all(is), want, "{name}");
            assert!(!want.is_empty());
        }
    }

    #[test]
    fn base64_is_read_as_buffer_from_reads_it() {
        for row in table(include_str!("../tests/data/js-base64.json")).as_array().unwrap() {
            let text = row[0].as_str().unwrap();
            let hex: String = base64_decode(text).iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(hex, row[1].as_str().unwrap(), "{text:?}");
            assert_eq!(is_base64(text), row[2] == true, "{text:?}");
        }
    }

    // As Node reads the bytes of a file: half a surrogate pair is kept by it, and is U+FFFD here.
    #[test]
    fn half_a_pair_is_read_as_the_replacement_sign_where_asked() {
        let read = |text| parse_lossy(text).map(|value| stringify(&value));
        assert_eq!(
            read(r#"{"a":"x\ud800y","\udc00":1}"#).unwrap(),
            "{\"a\":\"x\u{fffd}y\",\"\u{fffd}\":1}"
        );
        assert_eq!(
            read(r#"["\ud83d\ude00","\\ud800","\ud800\ud800\udc00"]"#).unwrap(),
            "[\"😀\",\"\\\\ud800\",\"\u{fffd}𐀀\"]"
        );
        assert_eq!(read("{"), Err(NotJson));
    }

    #[test]
    fn a_value_as_text_and_as_a_condition() {
        for (json, text, truthy) in [
            ("null", "null", false),
            ("true", "true", true),
            ("false", "false", false),
            ("0", "0", false),
            ("1.5", "1.5", true),
            ("\"\"", "", false),
            ("\"a\"", "a", true),
            ("[1,null,[2,3],{}]", "1,,2,3,[object Object]", true),
            ("{}", "[object Object]", true),
        ] {
            let value = parse(json).unwrap();
            assert_eq!((to_text(&value).as_str(), is_truthy(&value)), (text, truthy), "{json}");
        }
    }
}
