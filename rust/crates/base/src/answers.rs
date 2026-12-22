//! Checks a port against the recorded answers of the Node version: rust/answers/README.md says what a line holds.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::path::Path;

/// What a port gives where the JavaScript throws: `message` and `short` of the error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thrown {
    pub message: String,
    pub short: Option<String>,
}

impl Thrown {
    pub fn with_short(message: impl Into<String>, short: impl Into<String>) -> Self {
        Thrown {
            message: message.into(),
            short: Some(short.into()),
        }
    }
}

impl From<String> for Thrown {
    fn from(message: String) -> Self {
        Thrown { message, short: None }
    }
}

impl From<&str> for Thrown {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

/// Checks every recorded call of `function` in src/<module>.js: the same value or error, and the same change of the
/// arguments. A module in a folder is written with dots, `kinds.redis.words`. Returns how many calls there were.
/// Panics on a difference, and when nothing was recorded for that name.
pub fn check(module: &str, function: &str, port: impl FnMut(&mut [Value]) -> Result<Value, Thrown>) -> usize {
    check_in(&folder(), module, function, unmarked(module, function, port))
}

fn unmarked(
    module: &str,
    function: &str,
    mut port: impl FnMut(&mut [Value]) -> Result<Value, Thrown>,
) -> impl FnMut(&mut [Value], bool) -> Result<Value, Thrown> {
    let name = format!("{function} of {module}");
    move |args, marked| {
        assert!(!marked, "{name} has marked calls: use check_marked");
        port(args)
    }
}

/// As `check`, for a function with `marked` lines: the port gets true for a call that was made while the rule tester
/// marks, and then gives the `trace` too.
pub fn check_marked(
    module: &str,
    function: &str,
    port: impl FnMut(&mut [Value], bool) -> Result<Value, Thrown>,
) -> usize {
    check_in(&folder(), module, function, port)
}

/// `check_marked` with the answer files of another folder.
pub fn check_in(
    dir: &Path,
    module: &str,
    function: &str,
    mut port: impl FnMut(&mut [Value], bool) -> Result<Value, Thrown>,
) -> usize {
    let path = dir.join(format!("{module}.jsonl.gz"));
    let file = std::fs::File::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut count = 0;
    for line in BufReader::new(flate2::read::GzDecoder::new(file)).lines() {
        let pair: Value = serde_json::from_str(&line.expect("a line")).expect("JSON");
        if pair["f"] != function {
            continue;
        }
        count += 1;
        let recorded = pair["a"].as_array().expect("the arguments");
        let mut args = recorded.clone();
        let got = port(&mut args, pair["marked"] == true);
        let call = || format!("{function}{}", pair["a"]);
        match (pair.get("r"), got) {
            // As text, so that the order of the keys counts too.
            (Some(want), Ok(got)) => assert_eq!(got.to_string(), want.to_string(), "{}", call()),
            (None, Err(thrown)) => {
                assert_eq!(
                    thrown.message,
                    pair["e"]["message"].as_str().unwrap_or_default(),
                    "{}",
                    call()
                );
                assert_eq!(
                    thrown.short.as_deref(),
                    pair["e"]["short"].as_str(),
                    "short of {}",
                    call()
                );
            }
            (want, got) => panic!("{}: Node {want:?} or {:?}, Rust {got:?}", call(), pair.get("e")),
        }
        let after = pair.get("after").and_then(Value::as_array).unwrap_or(recorded);
        assert_eq!(
            Value::from(args).to_string(),
            Value::from(after.clone()).to_string(),
            "arguments of {}",
            call()
        );
    }
    assert!(count > 0, "no recorded call of {function} in {module}");
    count
}

/// `undefined`, as the answer files write it.
pub fn undefined() -> Value {
    json!({"$": "undefined"})
}

pub fn is_undefined(value: &Value) -> bool {
    value["$"] == "undefined"
}

/// The bytes of a recorded Buffer.
pub fn bytes(value: &Value) -> Option<Vec<u8>> {
    if value["$"] != "bytes" {
        return None;
    }
    base64_decode(value["v"].as_str()?)
}

/// A Buffer as the answer files write it.
pub fn from_bytes(bytes: &[u8]) -> Value {
    json!({"$": "bytes", "v": base64_encode(bytes)})
}

/// The items of a recorded Set, or the pairs of a recorded Map.
pub fn items<'a>(value: &'a Value, kind: &str) -> Option<&'a Vec<Value>> {
    if value["$"] != kind {
        return None;
    }
    value["v"].as_array()
}

/// A Set (`"set"`) or a Map (`"map"`, items are pairs) as the answer files write it.
pub fn collection(kind: &str, items: Vec<Value>) -> Value {
    json!({"$": kind, "v": items})
}

fn folder() -> std::path::PathBuf {
    std::env::var_os("KSPROXY_ANSWERS").map_or_else(
        || concat!(env!("CARGO_MANIFEST_DIR"), "/../../answers").into(),
        Into::into,
    )
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(bytes: &[u8]) -> String {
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

/// Only the form that Node writes.
fn base64_decode(text: &str) -> Option<Vec<u8>> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;

    /// A folder with the answers of one module `m`.
    fn folder(name: &str, lines: &[Value]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ksp-answers-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = std::fs::File::create(dir.join("m.jsonl.gz")).unwrap();
        let mut gz = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        for line in lines {
            writeln!(gz, "{line}").unwrap();
        }
        gz.finish().unwrap();
        dir
    }

    #[test]
    fn counts_the_calls_of_one_function() {
        let dir = folder(
            "count",
            &[
                json!({"f":"a","a":[1],"r":1}),
                json!({"f":"b","a":[],"r":2}),
                json!({"f":"a","a":[3],"r":3}),
            ],
        );
        assert_eq!(check_in(&dir, "m", "a", |a, _| Ok(a[0].clone())), 2);
    }

    #[test]
    #[should_panic(expected = "no recorded call of clop in m")]
    fn a_misspelt_name_fails() {
        let dir = folder("misspelt", &[json!({"f":"clip","a":[],"r":1})]);
        check_in(&dir, "m", "clop", |_, _| Ok(1.into()));
    }

    #[test]
    #[should_panic(expected = "no recorded call of clop in text")]
    fn a_misspelt_name_fails_for_check_too() {
        check("text", "clop", |_| Ok(Value::Null));
    }

    #[test]
    #[should_panic(expected = "a[1]")]
    fn a_wrong_value_fails() {
        let dir = folder("wrong", &[json!({"f":"a","a":[1],"r":1})]);
        check_in(&dir, "m", "a", |_, _| Ok(2.into()));
    }

    #[test]
    #[should_panic(expected = "a[]")]
    fn the_order_of_keys_counts() {
        let dir = folder("order", &[json!({"f":"a","a":[],"r":{"x":1,"y":2}})]);
        check_in(&dir, "m", "a", |_, _| Ok(json!({"y":2,"x":1})));
    }

    #[test]
    fn an_error_is_compared_by_message_and_short() {
        let dir = folder(
            "error",
            &[json!({"f":"a","a":[],"e":{"name":"Error","message":"no","short":"n"}})],
        );
        assert_eq!(check_in(&dir, "m", "a", |_, _| Err(Thrown::with_short("no", "n"))), 1);
    }

    #[test]
    #[should_panic(expected = "short of a[]")]
    fn a_missing_short_fails() {
        let dir = folder("noshort", &[json!({"f":"a","a":[],"e":{"message":"no","short":"n"}})]);
        check_in(&dir, "m", "a", |_, _| Err("no".into()));
    }

    #[test]
    #[should_panic(expected = "short of a[]")]
    fn a_short_that_node_does_not_have_fails() {
        let dir = folder("moreshort", &[json!({"f":"a","a":[],"e":{"message":"no"}})]);
        check_in(&dir, "m", "a", |_, _| Err(Thrown::with_short("no", "n")));
    }

    #[test]
    #[should_panic(expected = "Rust Ok")]
    fn a_value_where_node_threw_fails() {
        let dir = folder("threw", &[json!({"f":"a","a":[],"e":{"message":"no"}})]);
        check_in(&dir, "m", "a", |_, _| Ok(Value::Null));
    }

    #[test]
    fn the_arguments_are_left_as_after_says() {
        let dir = folder("after", &[json!({"f":"a","a":[[1]],"r":0,"after":[[1,2]]})]);
        let n = check_in(&dir, "m", "a", |a, _| {
            a[0].as_array_mut().unwrap().push(2.into());
            Ok(0.into())
        });
        assert_eq!(n, 1);
    }

    #[test]
    #[should_panic(expected = "arguments")]
    fn a_change_that_node_made_and_the_port_did_not_fails() {
        let dir = folder("noafter", &[json!({"f":"a","a":[[1]],"r":0,"after":[[1,2]]})]);
        check_in(&dir, "m", "a", |_, _| Ok(0.into()));
    }

    #[test]
    #[should_panic(expected = "arguments")]
    fn a_change_that_node_did_not_make_fails() {
        let dir = folder("extra", &[json!({"f":"a","a":[[1]],"r":0})]);
        check_in(&dir, "m", "a", |a, _| {
            a[0] = Value::Null;
            Ok(0.into())
        });
    }

    #[test]
    fn a_marked_line_says_so() {
        let dir = folder(
            "marked",
            &[
                json!({"f":"a","a":[],"r":false}),
                json!({"f":"a","a":[1],"r":true,"marked":true}),
            ],
        );
        assert_eq!(check_in(&dir, "m", "a", |_, marked| Ok(marked.into())), 2);
    }

    #[test]
    #[should_panic(expected = "check_marked")]
    fn check_refuses_marked_lines() {
        let dir = folder("unmarked", &[json!({"f":"a","a":[],"r":1,"marked":true})]);
        check_in(&dir, "m", "a", unmarked("m", "a", |_| Ok(1.into())));
    }

    #[test]
    fn values_without_a_json_form() {
        assert!(is_undefined(&undefined()));
        assert!(!is_undefined(&Value::Null));
        assert_eq!(undefined().to_string(), r#"{"$":"undefined"}"#);
        for (raw, text) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"\xff\xfe\x00z", "//4Aeg=="),
        ] {
            let value = from_bytes(raw);
            assert_eq!(value.to_string(), format!(r#"{{"$":"bytes","v":"{text}"}}"#));
            assert_eq!(bytes(&value).unwrap(), raw);
        }
        assert_eq!(bytes(&json!("Zg==")), None);
        assert_eq!(bytes(&json!({"$":"bytes","v":"!!!!"})), None);
        let set = collection("set", vec![json!(1)]);
        assert_eq!(set.to_string(), r#"{"$":"set","v":[1]}"#);
        assert_eq!(items(&set, "set").unwrap().len(), 1);
        assert_eq!(items(&set, "map"), None);
    }
}
