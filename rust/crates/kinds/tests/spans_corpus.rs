//! test/spans-corpus.test.js: the decisions of the corpus of test/spans-corpus.js. A decision made with marking off is
//! the one the code of 0.19.1 made, and a marked decision is the same decision with one more field, the trace, whose
//! verdict follows the order of the checks and whose marks lie in the words of the call, as the log keeps them.
//!
//! The calls are in tests/data/spans-corpus.jsonl.gz, written by the JavaScript (tests/data/make-spans-corpus.mjs).

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::sync::OnceLock;

use ksp_base::allowlist::{Mark, group_places, is_regex_rule, marked, regex_source, split_command};
use ksp_base::http::request::{RequestOptions, read_request, request_words};
use ksp_base::rules_id::sha256;
use ksp_base::spans::{MAX_SPANS, SPAN_ROLES, spans_of};
use ksp_base::traits::{Decided, Kinds};
use ksp_base::{Env, Object, answers, js};
use ksp_sql::engines::sql::{Dialect, read_statement};
use serde_json::Value;

struct Case {
    group: String,
    kind: String,
    target: Object,
    input: Value,
    plain: Decided,
    marked: Decided,
    label: String,
}

struct Corpus {
    kinds: Kinds,
    hashes: BTreeMap<String, String>,
    cases: Vec<Case>,
    base: String,
}

/// `corpusFolders`: the folders that the local and kubernetes targets name.
fn folders(base: &str) -> Env {
    let at = |name: &str| format!("{base}/{name}");
    for folder in ["work/sub", "work/vault", "manifests", "files", "st"] {
        std::fs::create_dir_all(at(folder)).expect("a folder");
    }
    for (name, text) in [
        ("work/a.txt", "x\n"),
        ("work/private.txt", "x\n"),
        ("work/.env", "x\n"),
        ("work/sub/b.txt", "x\n"),
        ("outside.txt", "o\n"),
        ("manifests/app.yaml", "kind: Pod\n"),
        ("files/app.properties", "color=blue\n"),
    ] {
        std::fs::write(at(name), text).expect("a file");
    }
    std::os::unix::fs::symlink(at("outside.txt"), at("work/link")).expect("a link");
    Env::from([
        ("KSPROXY_STATE_DIR".to_owned(), at("st")),
        ("KSPROXY_CONFIG_DIR".to_owned(), at("cfg")),
        ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
    ])
}

fn load() -> Corpus {
    let dir = std::env::temp_dir().join(format!("ksp-spans-{}", tmp_names::tag()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).expect("a folder");
    let base = std::fs::canonicalize(&dir).expect("its real path");
    let base = base.to_str().expect("UTF-8").to_owned();
    let env = folders(&base);
    let mut text = String::new();
    let data = include_bytes!("data/spans-corpus.jsonl.gz");
    flate2::read::GzDecoder::new(&data[..])
        .read_to_string(&mut text)
        .expect("the corpus");
    let text = text.replace("<base>", &base);
    let mut lines = text.lines().map(|line| js::parse(line).expect("JSON"));
    let hashes = lines.next().expect("the hashes");
    let hashes = hashes.as_object().expect("an object").iter();
    let hashes = hashes.map(|(group, hash)| (group.clone(), js::to_text(hash))).collect();
    let kinds = ksp_kinds::all();
    let mut cases = Vec::new();
    for line in lines {
        let group = js::to_text(&line["group"]);
        let name = js::to_text(&line["kind"]);
        let kind = kinds.iter().find(|kind| kind.names().key == name).expect("the kind");
        let target = line["target"].as_object().expect("a target").clone();
        for (n, input) in line["inputs"].as_array().expect("inputs").iter().enumerate() {
            cases.push(Case {
                group: group.clone(),
                kind: name.clone(),
                label: format!("{group} call {n}"),
                plain: kind.decide(&target, input, &env),
                marked: marked(|| kind.decide(&target, input, &env)),
                target: target.clone(),
                input: input.clone(),
            });
        }
    }
    Corpus {
        kinds,
        hashes,
        cases,
        base,
    }
}

fn corpus() -> &'static Corpus {
    static CORPUS: OnceLock<Corpus> = OnceLock::new();
    CORPUS.get_or_init(load)
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// The words of a call as the decision of its kind reads them, or None for a call its reader refuses.
fn words_of(kind: &str, input: &Value) -> Option<Vec<String>> {
    let text = input.as_str();
    match kind {
        "ssh" | "local" | "command" => split_command(text?).ok(),
        "kubernetes" => {
            let list = input.as_array().filter(|list| !list.is_empty())?;
            list.iter().map(|word| word.as_str().map(str::to_owned)).collect()
        }
        "http" => {
            let request = read_request(input, RequestOptions::default()).ok()?;
            Some(request_words(&request))
        }
        _ => read_statement(text?, Dialect::of(kind)?).ok(),
    }
}

/// The decision as Node gives it. One call differs as DIFFERENCES.md says: a match may take 100 ms there and 400 ms
/// here. It is the one made for that, on which the slow pattern of the corpus gives up in Node and ends here.
fn in_node_words(case: &Case) -> Value {
    let mut value = answers::in_node_words(case.plain.to_json());
    let slow = case.input.as_str() == Some(&"a".repeat(28));
    let listed = case.target.get("allow").and_then(Value::as_array);
    let listed = listed.is_some_and(|rules| rules.iter().any(|rule| rule == "regex((a+)+b)"));
    if slow && listed && case.kind != "local" && value["short"] == "not on allowlist" {
        let gave_up =
            "The rule regex((a+)+b) took longer than 100 ms on this command, so it was treated as not matching";
        value["reason"] = format!("{}. {gave_up}", js::to_text(&value["reason"])).into();
        value["short"] = "regex rule too slow".into();
    }
    value
}

#[test]
fn the_decisions_without_marks_are_those_of_the_code_of_0_19_1_for_every_kind_list_and_target() {
    let made = corpus();
    assert!(made.cases.len() > 10000, "the corpus has {} cases", made.cases.len());
    let mut groups: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for case in &made.cases {
        let line = js::stringify(&in_node_words(case)).replace(&made.base, "<base>");
        groups.entry(&case.group).or_default().push(line);
    }
    let now: BTreeMap<String, String> = groups
        .iter()
        .map(|(group, lines)| {
            let hash = sha256(lines.join("\n").as_bytes()).expect("a hash");
            let hex: String = hash[..8].iter().map(|byte| format!("{byte:02x}")).collect();
            ((*group).to_owned(), hex)
        })
        .collect();
    assert_eq!(now.keys().collect::<Vec<_>>(), made.hashes.keys().collect::<Vec<_>>());
    let changed: Vec<&String> = now.keys().filter(|group| now[*group] != made.hashes[*group]).collect();
    assert!(
        changed.is_empty(),
        "these groups decide otherwise than 0.19.1: {changed:?}"
    );
}

#[test]
fn a_marked_decision_without_its_trace_is_the_decision_made_without_marks() {
    for case in &corpus().cases {
        assert!(case.plain.ruled.trace().is_none(), "{}", case.label);
        let mut without = case.marked.to_json();
        without.as_object_mut().expect("a decision").shift_remove("trace");
        // A refusal of a check also carries the places of the refused words, which are no part of its object.
        assert_eq!(
            js::stringify(&without),
            js::stringify(&case.plain.to_json()),
            "{}",
            case.label
        );
    }
}

#[test]
fn the_trace_follows_the_order_of_the_checks() {
    let mut kinds = BTreeSet::new();
    for case in &corpus().cases {
        let decision = case.marked.to_json();
        let words = words_of(&case.kind, &case.input);
        let label = &case.label;
        let Some(trace) = case.marked.ruled.trace() else {
            assert!(words.is_none() || case.kind == "local", "{label} has no trace");
            continue;
        };
        kinds.insert(case.kind.as_str());
        let by = trace.by;
        assert!(
            ["allow", "block", "any", "programs", "none", "check", "reader"].contains(&by),
            "{label}"
        );
        assert!(trace.marks.len() <= 64, "{label}");
        let allowed = case.marked.is_allowed();
        let rules = |list: &str| case.target.get(list).and_then(Value::as_array);
        let rule = |list: &str| trace.at.and_then(|at| rules(list)?.get(at));
        if decision["blocked"] == true {
            assert_eq!(by, "block", "{label}");
            assert!(rule("block").is_some(), "{label}");
        } else {
            assert_ne!(by, "block", "{label}: by block without blocked");
        }
        if by == "reader" {
            assert!(!allowed, "{label}");
            assert!(words.is_none() || case.kind == "kubernetes", "{label}");
        }
        assert_eq!(allowed, ["allow", "any", "programs"].contains(&by), "{label}: {by}");
        if allowed && by == "allow" {
            assert_eq!(rule("allow"), Some(&decision["rule"]), "{label}");
        }
        if decision["unmatched"] == true {
            assert_eq!(by, "none", "{label}");
        }
        if by == "check" && trace.at.is_some() {
            assert!(rule("allow").is_some_and(Value::is_string), "{label}");
        }
    }
    let want = [
        "command",
        "http",
        "kubernetes",
        "local",
        "mysql",
        "postgres",
        "sqlite",
        "ssh",
    ];
    assert_eq!(kinds.into_iter().collect::<Vec<_>>(), want);
}

#[test]
fn every_mark_lies_in_the_words_joined_by_single_spaces_or_in_the_call_the_reader_read() {
    let mut counted = 0;
    for case in &corpus().cases {
        let marks = case.marked.ruled.trace().map_or(&[][..], |trace| &trace.marks);
        if marks.is_empty() {
            continue;
        }
        let words = words_of(&case.kind, &case.input);
        let label = &case.label;
        for mark in marks {
            counted += 1;
            match mark {
                Mark::Text { at, role } => {
                    assert!(SPAN_ROLES.contains(role) || *role == "refuse", "{label}");
                    let length = case.input.as_str().map(|text| utf16(text).len());
                    assert!(length.is_some_and(|length| *at < length), "{label}");
                }
                Mark::Words { from, to, role, .. } => {
                    assert!(SPAN_ROLES.contains(role), "{label}: {role}");
                    let joined = utf16(&words.as_ref().expect("the words").join(" ")).len();
                    assert!(from < to && *to <= joined, "{label}: {mark:?} in {joined}");
                }
            }
        }
    }
    assert!(counted > 10000, "{counted} marks");
}

#[test]
fn the_word_places_of_each_kind_give_the_words_of_its_decision_in_the_call_as_the_log_keeps_it() {
    let made = corpus();
    let mut checked = 0;
    for case in &made.cases {
        let Some(words) = words_of(&case.kind, &case.input) else {
            continue;
        };
        let kind = made
            .kinds
            .iter()
            .find(|kind| kind.names().key == case.kind)
            .expect("the kind");
        let places = kind.word_places(&case.input).expect("places");
        let label = &case.label;
        assert_eq!(places.words.len(), words.len(), "{label}");
        let text = utf16(&places.text);
        for (i, (place, word)) in places.words.iter().zip(&words).enumerate() {
            let word = utf16(word);
            assert_eq!(place.length, word.len(), "{label}");
            // As `slice`, which clamps: a word behind the cut keeps nothing.
            let start = place.at.min(text.len());
            let shown = &text[start..(place.at + place.kept).min(text.len()).max(start)];
            let shown = String::from_utf16_lossy(shown);
            let want = String::from_utf16_lossy(&word[..place.kept]);
            assert!(
                shown == want || js::lower(&shown) == js::lower(&want),
                "{label}: word {i} {want:?} is {shown:?}"
            );
            checked += 1;
        }
    }
    assert!(checked > 50000, "{checked} words");
}

#[test]
fn the_spans_of_every_marked_decision_lie_in_the_logged_call_sorted_at_most_32_with_known_roles() {
    let made = corpus();
    let mut spanned = 0;
    for case in &made.cases {
        let kind = made
            .kinds
            .iter()
            .find(|kind| kind.names().key == case.kind)
            .expect("the kind");
        let spans = spans_of(|| kind.word_places(&case.input), case.marked.ruled.trace());
        if spans.is_empty() {
            continue;
        }
        spanned += 1;
        let text = utf16(&kind.word_places(&case.input).expect("places").text).len();
        let label = &case.label;
        assert!(spans.len() <= MAX_SPANS, "{label}");
        for (i, span) in spans.iter().enumerate() {
            assert!(SPAN_ROLES.contains(&span.role), "{label}");
            assert!(span.from < span.to && span.to <= text, "{label}");
            if i > 0 {
                assert!(spans[i - 1].from <= span.from, "{label}");
            }
        }
    }
    assert!(spanned > 4000, "{spanned} decisions with spans");
}

#[test]
fn wherever_a_regex_rule_allowed_or_blocked_by_a_match_one_run_with_indices_finds_the_match_again() {
    let mut found = 0;
    for case in &corpus().cases {
        let Some(trace) = case.marked.ruled.trace() else {
            continue;
        };
        if !["allow", "block"].contains(&trace.by) || trace.marks.is_empty() {
            continue;
        }
        let list = case.target.get(trace.by).and_then(Value::as_array);
        let rule = list.zip(trace.at).and_then(|(list, at)| list.get(at)?.as_str());
        let Some(rule) = rule.filter(|rule| is_regex_rule(rule)) else {
            continue;
        };
        let source = if trace.by == "allow" {
            regex_source(rule).to_owned()
        } else {
            format!("(?s:{})", regex_source(rule))
        };
        let words = words_of(&case.kind, &case.input).expect("the words");
        let without: Vec<&str> = words
            .iter()
            .map(String::as_str)
            .filter(|word| *word != "+body")
            .collect();
        let found_in = |text: &str| group_places(&source, text).is_some();
        assert!(
            found_in(&words.join(" ")) || found_in(&without.join(" ")),
            "{}",
            case.label
        );
        found += 1;
    }
    assert!(found > 200, "{found} regex decisions");
}
