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
