//! Checks a port against the recorded answers of the Node version: rust/answers/README.md says what a line holds.

// The one place for what clippy.toml disallows elsewhere.
#![allow(clippy::disallowed_methods)]

use crate::js::{self, base64_decode, base64_encode};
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
    /// An error with its short text.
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
    for line in BufReader::new(flate2::read::MultiGzDecoder::new(file)).lines() {
        let pair = js::parse(&reworded(&line.expect("a line"))).expect("JSON");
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
            (Some(want), Ok(got)) => assert_eq!(js::stringify(&got), js::stringify(want), "{}", call()),
            (None, Err(thrown)) => {
                assert!(!pair["e"].is_null(), "a line with neither r nor e: {}", call());
                let short = pair["e"].get("short");
                assert!(
                    short.is_none_or(Value::is_string),
                    "a short that is no text: {}",
                    call()
                );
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
            js::stringify(&args.into()),
            js::stringify(&after.clone().into()),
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

/// Whether a recorded value is `undefined`.
pub fn is_undefined(value: &Value) -> bool {
    value["$"] == "undefined"
}

/// A number as the answer files write it: NaN, the infinities and -0 have no form in JSON. A port gives a number that
/// can be one of them through this, or a `null` of Node would be taken for it.
pub fn number(number: f64) -> Value {
    let text = match number {
        n if n.is_nan() => "NaN",
        n if n == f64::INFINITY => "Infinity",
        n if n == f64::NEG_INFINITY => "-Infinity",
        n if n == 0.0 && n.is_sign_negative() => "-0",
        n => return js::number(n),
    };
    json!({"$": "number", "v": text})
}

/// The bytes of a recorded Buffer.
pub fn bytes(value: &Value) -> Option<Vec<u8>> {
    if value["$"] != "bytes" {
        return None;
    }
    let text = value["v"].as_str()?;
    js::is_base64(text).then(|| base64_decode(text))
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

// The texts that the program words otherwise than Node, since there they name Node or say what is not so here: as Node
// has it, and as the program says it.
const REWORDED: [(&str, &str); 2] = [
    (
        "is set by ksproxy or by Node for the connection",
        "is set by ksproxy for the connection",
    ),
    (
        "checked against the CAs that Node trusts, the extra CAs and",
        "checked against the system's CAs, those of NODE_EXTRA_CA_CERTS, the extra CAs and",
    ),
];

/// A recorded line with the texts of the program in place of those of Node that it words otherwise.
pub fn reworded(line: &str) -> String {
    REWORDED
        .iter()
        .fold(line.to_owned(), |line, (node, own)| line.replace(node, own))
}

/// An answer of the port in the words of Node, where they differ only by the time that a match may take
/// (rust/DIFFERENCES.md).
pub fn in_node_words(value: Value) -> Value {
    match value {
        Value::String(text) => text.replace("than 400 ms", "than 100 ms").into(),
        Value::Array(items) => items.into_iter().map(in_node_words).collect::<Vec<_>>().into(),
        Value::Object(object) => {
            let object = object.into_iter().map(|(key, value)| (key, in_node_words(value)));
            object.collect::<serde_json::Map<_, _>>().into()
        }
        other => other,
    }
}

/// As `check`, for recorded calls that name folders under `/tmp`: they are replayed under the real `/tmp`, which is
/// `/private/tmp` on macOS, and the name is put back in the answer, as the recorder does for names.
pub fn check_in_real_tmp(
    module: &str,
    function: &str,
    port: impl FnMut(&mut [Value]) -> Result<Value, Thrown>,
) -> usize {
    check(module, function, replayed_under(&real_tmp(), port))
}

/// `check_marked` with the folders of `/tmp` replayed as `check_in_real_tmp` does.
pub fn check_marked_in_real_tmp(
    module: &str,
    function: &str,
    mut port: impl FnMut(&mut [Value], bool) -> Result<Value, Thrown>,
) -> usize {
    let real = real_tmp();
    check_marked(module, function, |args, marked| {
        replayed_under(&real, |moved: &mut [Value]| port(moved, marked))(args)
    })
}

// What to say of a recorded folder that is here and is not this user's, as one that a recording made as root left.
fn someone_elses(folder: &Path, me: u32) -> Option<String> {
    let owner = std::os::unix::fs::MetadataExt::uid(&std::fs::symlink_metadata(folder).ok()?);
    (owner != me).then(|| {
        format!(
            "the folder {} belongs to someone else (user {owner}): a replay asks the disk about it, so its answers may \
             differ; remove it, or run the tests as that user",
            folder.display()
        )
    })
}

fn real_tmp() -> String {
    std::fs::canonicalize("/tmp").map_or_else(|_| "/tmp".into(), |path| path.display().to_string())
}

// Each folder `from` written `to`, where it stands as a folder: alone or before "/". One pass: the first pair that
// matches at a place is taken, and what is written is not looked at again.
fn renamed_text(text: &str, pairs: &[(String, String)]) -> String {
    let ends = |after: &str| !after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        let found = pairs
            .iter()
            .find(|(from, _)| rest.strip_prefix(from.as_str()).is_some_and(ends));
        let taken = match found {
            Some((from, to)) => {
                out.push_str(to);
                from.len()
            }
            None => {
                out.push(next);
                next.len_utf8()
            }
        };
        rest = rest.get(taken..).unwrap_or_default();
    }
    out
}

fn renamed_folder(value: &Value, pairs: &[(String, String)]) -> Value {
    match value {
        Value::String(text) => renamed_text(text, pairs).into(),
        Value::Array(items) => items.iter().map(|item| renamed_folder(item, pairs)).collect(),
        Value::Object(object) => {
            let entries = object
                .iter()
                .map(|(key, value)| (key.clone(), renamed_folder(value, pairs)));
            entries.collect::<serde_json::Map<_, _>>().into()
        }
        other => other.clone(),
    }
}

// The names of the recorder's own folders of /tmp in the arguments: those that end in "tmp" and three digits.
fn recorded_folders(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(text) => {
            for after in text.split("/tmp/").skip(1) {
                let name = after
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                    .next();
                let name = name.unwrap_or_default();
                let digits = name.len() - name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
                let temporary = name.trim_end_matches(|c: char| c.is_ascii_digit()).ends_with("tmp");
                if digits == 3 && temporary && !found.iter().any(|known| known == name) {
                    found.push(name.into());
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| recorded_folders(item, found)),
        Value::Object(object) => object.values().for_each(|item| recorded_folders(item, found)),
        _ => {}
    }
}

// The folders of one call and what they are called under `real`. A folder of the recorder gets a name as much shorter
// as `real` is longer than /tmp, so that its paths keep their length; its end stays, which tells folders apart.
fn folder_pairs(args: &[Value], real: &str) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    let longer = real.len().saturating_sub("/tmp".len());
    if longer > 0 {
        let mut names = Vec::new();
        args.iter().for_each(|arg| recorded_folders(arg, &mut names));
        let mut taken: Vec<String> = Vec::new();
        for name in names {
            let length = name.len().saturating_sub(longer).max(1);
            let mut short = name.get(name.len() - length..).unwrap_or(&name).to_owned();
            let mut other = 0;
            while taken.contains(&short) && other < 9 {
                other += 1;
                short.replace_range(..1, &other.to_string());
            }
            // A file system that folds case, as a Mac's does, also takes the name written in capitals.
            let capitals = format!("/TMP/{}", name.to_ascii_uppercase());
            pairs.push((capitals, format!("/TMP/{}", short.to_ascii_uppercase())));
            pairs.push((format!("/tmp/{name}"), format!("{real}/{short}")));
            taken.push(short);
        }
    }
    pairs.push(("/tmp".into(), real.into()));
    pairs
}

fn replayed_under(
    real: &str,
    mut port: impl FnMut(&mut [Value]) -> Result<Value, Thrown>,
) -> impl FnMut(&mut [Value]) -> Result<Value, Thrown> {
    let real = real.to_owned();
    let mut told = std::collections::HashSet::new();
    move |args| {
        // Printed with the failure of the test that it may cause.
        let mut folders = Vec::new();
        args.iter().for_each(|arg| recorded_folders(arg, &mut folders));
        for folder in folders.iter().filter(|folder| !told.contains(*folder)) {
            // SAFETY: geteuid only reads.
            let note = someone_elses(&Path::new(&real).join(folder), unsafe { libc::geteuid() });
            if let Some(note) = note {
                eprintln!("{note}");
            }
        }
        told.extend(folders);
        let there = folder_pairs(args, &real);
        // Back, the longer path first: a folder of its own before the folder that holds it.
        let mut back: Vec<(String, String)> = there.iter().map(|(from, to)| (to.clone(), from.clone())).collect();
        back.sort_by_key(|(from, _)| std::cmp::Reverse(from.len()));
        // The port gets a copy: the arguments are compared with the recorded ones afterwards.
        let mut moved: Vec<Value> = args.iter().map(|arg| renamed_folder(arg, &there)).collect();
        match port(&mut moved) {
            Ok(value) => Ok(renamed_folder(&value, &back)),
            Err(thrown) => Err(Thrown {
                message: renamed_text(&thrown.message, &back),
                ..thrown
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

    use super::*;

    #[test]
    fn a_recorded_line_gets_the_texts_of_the_program() {
        let line = r#"{"r":"header \"host\": is set by ksproxy or by Node for the connection, so it is refused"}"#;
        let want = r#"{"r":"header \"host\": is set by ksproxy for the connection, so it is refused"}"#;
        assert_eq!(reworded(line), want);
        let line = "checked against the CAs that Node trusts, the extra CAs and the host";
        let want = "checked against the system's CAs, those of NODE_EXTRA_CA_CERTS, the extra CAs and the host";
        assert_eq!(reworded(line), want);
        assert_eq!(reworded("the CAs that Node trusts"), "the CAs that Node trusts");
    }
    use std::io::Write;
    use std::path::PathBuf;

    /// A folder with the answers of one module `m`.
    fn folder(name: &str, lines: &[Value]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ksp-answers-{}-{name}", tmp_names::tag()));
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

    #[test]
    #[should_panic(expected = "neither r nor e")]
    fn a_line_without_an_answer_fails() {
        let dir = folder("none", &[json!({"f":"a","a":[]})]);
        check_in(&dir, "m", "a", |_, _| Err("".into()));
    }

    #[test]
    #[should_panic(expected = "short that is no text")]
    fn a_short_that_is_no_text_fails() {
        let dir = folder("oddshort", &[json!({"f":"a","a":[],"e":{"message":"no","short":7}})]);
        check_in(&dir, "m", "a", |_, _| Err("no".into()));
    }

    #[test]
    fn a_number_that_json_has_no_form_for_is_written_as_the_files_write_it() {
        assert_eq!(number(f64::NAN).to_string(), r#"{"$":"number","v":"NaN"}"#);
        assert_eq!(number(f64::INFINITY).to_string(), r#"{"$":"number","v":"Infinity"}"#);
        assert_eq!(
            number(f64::NEG_INFINITY).to_string(),
            r#"{"$":"number","v":"-Infinity"}"#
        );
        assert_eq!(number(-0.0).to_string(), r#"{"$":"number","v":"-0"}"#);
        assert_eq!(number(2.0), json!(2));
    }

    #[test]
    fn numbers_are_compared_by_value_and_every_member_of_a_file_is_read() {
        let dir = folder("forms", &[json!({"f":"a","a":[],"r":{"x":1}})]);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        writeln!(gz, "{}", json!({"f":"a","a":[],"r":{"x":1}})).unwrap();
        let mut file = std::fs::File::options()
            .append(true)
            .open(dir.join("m.jsonl.gz"))
            .unwrap();
        file.write_all(&gz.finish().unwrap()).unwrap();
        assert_eq!(check_in(&dir, "m", "a", |_, _| Ok(json!({"x":1.0}))), 2);
    }

    // The modules of the JavaScript that are ported, with the file whose tests name their functions. A session that
    // ports a module adds it here.
    const PORTED: [(&str, &str); 20] = [
        ("audit.js sanitizeForTerminal", "text"),
        ("audit.js", "audit"),
        ("checks.js", "checks"),
        ("allowlist.js", "allowlist"),
        ("block.js", "block"),
        ("kinds/ssh/login-texts.js", "login_texts"),
        ("kinds/ssh/password-login.js", "login_texts"),
        ("kinds/ssh/master.js knownHostsFiles", "checks"),
        ("kinds/mcp/index.js refusedText", "mcp_names"),
        ("secret-file.js isSecretRef", "refs"),
        ("secret-sources.js notSetName", "refs"),
        ("exec.js", "exec"),
        ("json-place.js", "json_place"),
        ("kinds/shared.js", "shared"),
        ("paths.js", "paths"),
        ("rules-id.js", "rules_id"),
        ("server-change.js", "server_change"),
        ("session.js", "session"),
        ("started.js", "started"),
        ("text.js", "text"),
    ];
    // Recorded, ported, and not compared: each with the reason.
    const NOT_COMPARED: [&str; 6] = [
        // The engine here has no fault with the flag `i`, so nothing is refused (the doc comment of allowlist).
        "allowlist.js caseGroupProblem",
        // Recorded in folders that are gone at a replay; tests by hand.
        "paths.js ensureDir",
        "paths.js writeFileAtomic",
        "session.js writeSession",
        "session.js readSession",
        "session.js clearSession",
    ];

    // A reminder and no proof: the name is looked for anywhere in the file, in a comment too.
    // The text of a module: its file and the files of its folder.
    fn source_of(module: &str) -> String {
        let mut text = std::fs::read_to_string(format!("{module}.rs")).unwrap_or_default();
        for entry in std::fs::read_dir(module).into_iter().flatten().flatten() {
            let path = entry.path().to_string_lossy().into_owned();
            text += &source_of(path.strip_suffix(".rs").unwrap_or(&path));
        }
        text
    }

    #[test]
    fn every_recorded_function_of_a_ported_module_is_compared() {
        let report =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../answers/REPORT.json")).unwrap();
        let report = js::parse(&report).unwrap();
        let mut missing = Vec::new();
        for (name, counts) in report["report"].as_object().unwrap() {
            let (module, function) = name.split_once(' ').unwrap();
            // A row for one function comes before the row of its module.
            let ported = PORTED
                .iter()
                .find(|(ported, _)| ported == name)
                .or_else(|| PORTED.iter().find(|(ported, _)| *ported == module));
            let Some((_, file)) = ported else {
                continue;
            };
            let source = source_of(&format!("{}/src/{file}", env!("CARGO_MANIFEST_DIR")));
            let named = source.contains(&format!("\"{function}\""));
            if counts["kept"].as_u64() > Some(0) && !named && !NOT_COMPARED.contains(&name.as_str()) {
                missing.push(name.clone());
            }
        }
        assert!(missing.is_empty(), "recorded and compared by no test: {missing:?}");
    }

    #[test]
    fn the_words_of_node_for_a_slow_rule() {
        let ours = json!({"reason": "took longer than 400 ms", "list": ["than 400 ms", 1], "n": null});
        let node = json!({"reason": "took longer than 100 ms", "list": ["than 100 ms", 1], "n": null});
        assert_eq!(js::stringify(&in_node_words(ours)), js::stringify(&node));
    }

    #[test]
    fn a_recorded_tmp_is_replayed_in_the_real_one() {
        let mut args = [json!({"cwd": "/tmp/x", "PATH": "/bin:/tmp/y", "tmp": "/tmp", "other": "/tmpfile"})];
        let mut seen = Vec::new();
        let mut port = replayed_under("/private/tmp", |args: &mut [Value]| {
            seen.push(args[0].clone());
            Ok(json!([args[0]["cwd"], "/private/tmp", "/private/var"]))
        });
        let got = port(&mut args).unwrap();
        drop(port);
        assert_eq!(
            seen[0],
            json!({"cwd": "/private/tmp/x", "PATH": "/bin:/private/tmp/y", "tmp": "/private/tmp", "other": "/tmpfile"})
        );
        assert_eq!(got, json!(["/tmp/x", "/tmp", "/private/var"]));
        // The arguments that are compared afterwards are the recorded ones.
        assert_eq!(args[0]["cwd"], "/tmp/x");
        let mut port = replayed_under("/private/tmp", |_: &mut [Value]| Err("no /private/tmp/x".into()));
        assert_eq!(port(&mut args), Err("no /tmp/x".into()));
    }
    // The recorder's folders get shorter names, so that a path is as long under the real /tmp as it was recorded:
    // answers depend on the length of a path. Two names that end alike stay two.
    #[test]
    fn the_folders_of_the_recorder_keep_the_length_of_their_paths() {
        let given = "/tmp/ks-lo-tmp001/a:/tmp/ks-lp-tmp001:/tmp/b:/TMP/KS-LO-TMP001/c";
        let mut seen = String::new();
        let mut port = replayed_under("/private/tmp", |args: &mut [Value]| {
            seen = args[0].as_str().unwrap().to_owned();
            Ok(args[0].clone())
        });
        let mut args = [json!(given)];
        assert_eq!(port(&mut args), Ok(args[0].clone()));
        drop(port);
        assert_eq!(seen, "/private/tmp/p001/a:/private/tmp/1001:/private/tmp/b:/TMP/P001/c");
    }
    // A replay asks the real disk about recorded paths: a failure says when one of the folders is another user's.
    #[test]
    fn a_folder_of_another_user_is_named() {
        let folder = std::env::temp_dir().join(format!("ksp-answers-{}", tmp_names::tag()));
        std::fs::create_dir(&folder).unwrap();
        let owner = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(&folder).unwrap());
        let (mine, other) = (
            someone_elses(&folder, owner),
            someone_elses(&folder, owner.wrapping_add(1)),
        );
        std::fs::remove_dir(&folder).unwrap();
        assert_eq!(mine, None);
        let note = format!("the folder {} belongs to someone else", folder.display());
        assert!(
            other.as_deref().is_some_and(|said| said.starts_with(&note)),
            "{other:?}"
        );
        assert_eq!(someone_elses(&folder, owner), None, "no such folder");
    }
}
