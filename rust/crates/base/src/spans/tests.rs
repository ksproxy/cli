//! The recorded answers of src/spans.js, and the cases of its tests that no answer holds (CASES-rules.md).

use super::*;
use crate::answers::check;
use serde_json::json;

const NODE: &str = "spans";

fn places(places: &Places) -> Value {
    let words = places
        .words
        .iter()
        .map(|word| json!({"at": word.at, "length": word.length, "kept": word.kept}));
    json!({"text": places.text, "words": words.collect::<Vec<_>>(), "rawKept": places.raw_kept})
}

#[test]
fn answers_as_node() {
    check(NODE, "commandPlaces", |a| {
        Ok(a[0]
            .as_str()
            .map_or(Value::Null, |command| places(&command_places(command))))
    });
    check(NODE, "argsPlaces", |a| {
        let args = a[0]
            .as_array()
            .and_then(|args| args.iter().map(|arg| arg.as_str().map(str::to_owned)).collect());
        Ok(args.map_or(Value::Null, |args: Vec<String>| places(&args_places(&args))))
    });
    check(NODE, "requestPlaces", |a| {
        let (Some(method), Some(path), Some(text)) = (a[0]["method"].as_str(), a[0]["path"].as_str(), a[1].as_str())
        else {
            return Ok(Value::Null);
        };
        Ok(places(&request_places(method, path, a[0].get("body").is_some(), text)))
    });
    check(NODE, "statementPlaces", |a| {
        // The words come from the reader of the sql leaf: here what it gives for the one statement it reads.
        let words: &[(usize, usize)] = match a[0].as_str() {
            None => return Ok(Value::Null),
            Some("SELECT 'A b' FROM t;") => &[(0, 6), (7, 5), (13, 4), (18, 1)],
            Some(_) => &[],
        };
        Ok(places(&statement_places(a[0].as_str().unwrap(), words)?))
    });
}

fn mark(from: usize, to: usize, role: &'static str) -> Mark {
    Mark::Words {
        from,
        to,
        role,
        group: None,
    }
}

fn spans(places: Option<Places>, marks: Vec<Mark>) -> Vec<(usize, usize, &'static str, Option<usize>)> {
    let trace = Trace::new("allow", Some(0), marks);
    let spans = spans_of(|| places, Some(&trace));
    spans
        .into_iter()
        .map(|span| (span.from, span.to, span.role, span.group))
        .collect()
}

fn on(command: &str, marks: Vec<Mark>) -> Vec<(usize, usize, &'static str, Option<usize>)> {
    spans(Some(command_places(command)), marks)
}

#[test]
fn marks_become_spans_of_the_logged_text() {
    // Merged across spaces and tabs, the same span once, sorted.
    let marks = vec![mark(3, 5, "match"), mark(0, 2, "match"), mark(0, 2, "match")];
    assert_eq!(on("ls\t -l", marks), [(0, 6, "match", None)]);
    // A mark on the separator maps to the end of the word before it; groups keep their number and are never merged.
    let group = |from, to, n| Mark::Words {
        from,
        to,
        role: "group",
        group: Some(n),
    };
    let marks = vec![group(0, 5, 1), group(3, 4, 2), mark(2, 3, "wild")];
    let expected = [(0, 6, "group", Some(1)), (2, 4, "wild", None), (4, 5, "group", Some(2))];
    assert_eq!(on("ls  -l", marks), expected);
    let marks = vec![group(0, 2, 1), group(3, 5, 1)];
    let expected = [(0, 2, "group", Some(1)), (4, 6, "group", Some(1))];
    assert_eq!(on("ls  -l", marks), expected);
    // Past the joined words: dropped.
    assert_eq!(on("ls  -l", vec![mark(5, 6, "wild")]), []);
    let many = (0..40).map(|i| mark(2 * i, 2 * i + 1, if i % 2 == 0 { "match" } else { "wild" }));
    assert_eq!(on(&["a"; 40].join(" "), many.collect()).len(), MAX_SPANS);
}

#[test]
fn a_place_that_the_log_does_not_keep_is_dropped() {
    let long = format!("cat {}", "a".repeat(2100));
    assert_eq!(on(&long, vec![mark(4, 2004, "wild")]), []);
    assert_eq!(on(&long, vec![mark(4, 1999, "wild")]), [(4, 1999, "wild", None)]);
    let character = |at| vec![Mark::Text { at, role: "refuse" }];
    assert_eq!(on("ls a\u{1f600}", character(4)), [(4, 6, "refuse", None)]);
    assert_eq!(on("ls a\u{1f600}", character(3)), [(3, 4, "refuse", None)]);
    assert_eq!(on(&long, character(2050)), []);
    // A kubernetes call has no text that a reader read, and a refused statement no words.
    assert_eq!(spans(Some(args_places(&["get".to_owned()])), character(0)), []);
    let marks = vec![character(7).remove(0), mark(0, 6, "match")];
    assert_eq!(
        spans(statement_places("select $1", &[]).ok(), marks),
        [(7, 8, "refuse", None)]
    );
}

#[test]
fn no_spans_without_marks_or_places() {
    assert_eq!(on("ls", Vec::new()), []);
    assert_eq!(spans(None, vec![mark(0, 1, "match")]), []);
    assert!(spans_of(|| Some(command_places("ls")), None).is_empty());
    // The kind is not asked when there is nothing to show.
    assert!(spans_of(|| panic!("asked"), None).is_empty());
}

#[test]
fn a_request_and_its_clips() {
    let path = format!("/a/{}", "s".repeat(600));
    let places = request_places("GET", &path, false, "");
    assert_eq!(places.words[2], WordPlace::new(6, 601, 509));
    let text = "post /api/items?q=v +body";
    let places = request_places("post", "/api/items", true, text);
    let words = places.words.iter().map(|word| &text[word.at..word.at + word.length]);
    assert_eq!(words.collect::<Vec<_>>(), ["post", "/api", "/items", "+body"]);
    let span = Span {
        from: 1,
        to: 2,
        role: "group",
        group: Some(3),
    };
    assert_eq!(span.to_json(), json!({"from": 1, "to": 2, "role": "group", "g": 3}));
    assert!(SPAN_ROLES.contains(&span.role));
}

#[test]
fn a_list_of_words_that_is_not_of_the_text_is_an_error() {
    let text = "say \u{1f600} x";
    assert!(statement_places(text, &[(0, 3), (4, 2), (7, 1)]).is_ok());
    assert!(statement_places("", &[]).is_ok());
    for wrong in [
        &[(8, 1)][..],
        &[(100, 1)],
        &[(usize::MAX, usize::MAX)],
        &[(5, 1)],
        &[(4, 2), (0, 3)],
        &[(0, 3), (0, 3)],
        &[(0, 0)],
        &[(0, usize::MAX)],
        &[(7, 3)],
    ] {
        assert!(statement_places(text, wrong).is_err(), "{wrong:?}");
    }
    assert!(statement_places("", &[(0, 1)]).is_err());
    // In lower case, U+0130 is two units. The words are those of the reader, and no span panics past the end.
    let places = statement_places("\u{130}=\u{130}", &[(0, 2), (1, 1), (2, 2)]).ok();
    let marks = vec![mark(0, 2, "match"), mark(3, 4, "match"), mark(5, 7, "wild")];
    assert_eq!(
        spans(places, marks),
        [(0, 2, "match", None), (1, 2, "match", None), (2, 4, "wild", None)]
    );
}
