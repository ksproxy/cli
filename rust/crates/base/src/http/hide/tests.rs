use super::*;
use crate::answers;
use serde_json::Value;

#[test]
fn hide_secrets_answers_as_node() {
    answers::check("kinds.engines.http", "hideSecrets", |a| {
        let values: Vec<&str> = a[1]
            .as_array()
            .ok_or("no values")?
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let lines = a.get(2).is_none_or(|o| o["lines"] != false);
        Ok(hide_secrets(a[0].as_str().ok_or("no text")?, &values, lines).into())
    });
}

// test/http-engine.test.js
#[test]
fn every_value_is_replaced_the_longest_first() {
    assert_eq!(
        hide_secrets("a tok-1 and Bearer tok-1 and tok-12", &["tok-1", "tok-12", ""], true),
        "a [hidden] and Bearer [hidden] and [hidden]"
    );
    assert_eq!(hide_secrets("nothing", &[] as &[&str], true), "nothing");
}

#[test]
fn overlapping_values_become_one_and_touching_ones_two() {
    assert_eq!(hide_secrets("abcdef", &["abcd", "cdef"], true), "[hidden]");
    assert_eq!(hide_secrets("abcd", &["ab", "cd"], true), "[hidden][hidden]");
    assert_eq!(hide_secrets("aaaa", &["aa"], true), "[hidden]");
    // A value that is a piece of the word "hidden" cannot make the text grow again.
    assert_eq!(hide_secrets("x id y", &["x", "id"], true), "[hidden] [hidden] y");
    assert_eq!(hide_secrets("é€é€", &["€é"], true), "é[hidden]€");
}

#[test]
fn a_line_of_a_key_is_hidden_by_itself_only_when_long_enough_and_asked_for() {
    let key = "first-line-of-key\r\n}\nsecond-line-of-key";
    let text = "a first-line-of-key b } c second-line-of-key";
    assert_eq!(hide_secrets(text, &[key], true), "a [hidden] b } c [hidden]");
    assert_eq!(hide_secrets(text, &[key], false), text);
    // Also without its indent; a line of blanks alone is none.
    let indented = "x:\n    indented-secret\n          \ny";
    assert_eq!(hide_secrets("say indented-secret", &[indented], true), "say [hidden]");
    assert_eq!(hide_secrets("a          b", &[indented], true), "a          b");
}

// Review: only a "\r" that a "\n" follows belongs to the line end.
#[test]
fn a_return_at_the_end_of_the_last_line_stays_part_of_it() {
    let value = "secret-1\r\nsecretx\r";
    assert_eq!(hide_secrets("say secretx\r now", &[value], true), "say [hidden] now");
    assert_eq!(hide_secrets("say secret-1 now", &[value], true), "say [hidden] now");
    // Without the "\r" the last line is no line of the value.
    assert_eq!(hide_secrets("say secretx now", &[value], true), "say secretx now");
    // It is one once the blanks at its ends are off, which Node's trim takes too.
    assert_eq!(
        hide_secrets("say secretxy now", &["a\n secretxy\r"], true),
        "say [hidden] now"
    );
}

// Review: a long text of one letter with a long value of it took many seconds.
#[test]
fn many_overlapping_hits_and_many_lines_are_fast() {
    let text = "a".repeat(2 << 20);
    let value = "a".repeat(1000);
    let started = std::time::Instant::now();
    assert_eq!(hide_secrets(&text, &[&value], true), "[hidden]");
    // Thousands of lines that start alike, in a text that holds their start everywhere.
    let lines: Vec<String> = (0..3000)
        .map(|i| format!("bbbbbbbbbb-{i:05}-{}", "b".repeat(30)))
        .collect();
    let text = "b".repeat(1 << 20);
    assert_eq!(hide_secrets(&text, &[lines.join("\n")], true), text);
    // 1 s here; looking again from each place of a hit takes 46 s.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
}

// Review: many values that are not there, and many lines that start alike.
#[test]
fn values_that_are_not_there_and_lines_of_16_bytes_cost_little() {
    // Text of letters and blanks with no pattern in it, 4 MB.
    let mut seed = 1u32;
    let text: String = (0..4 << 20)
        .map(|_| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            char::from(b"abcdefghijklmnopqrstuvwxyz     "[(seed >> 16) as usize % 31])
        })
        .collect();
    let absent: Vec<String> = (0..200).map(|i| format!("secret-value-{i}")).collect();
    let started = std::time::Instant::now();
    assert_eq!(hide_secrets(&text, &absent, false), text);
    eprintln!("values {:?}", started.elapsed());
    let lines: Vec<String> = (0..8000).map(|i| format!("abcdefgh-{i:05}-abcdef")).collect();
    // A text that holds the start of those lines at many places.
    let text = "abcdefgh-".repeat(1 << 14);
    let started = std::time::Instant::now();
    assert_eq!(hide_secrets(&text, &[lines.join("\n")], true), text);
    eprintln!("lines {:?}", started.elapsed());
    // 0.2 s here; one search of the text for each line takes 16 s.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}
