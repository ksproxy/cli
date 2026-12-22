//! The marks of a decision, for the rule tester: what decided, and the places in the words that it stands on. A decision
//! made while nothing marks has no trace, and is else the same.

use super::naming::group_places;
use super::words::{AllowError, Refusal, is_regex_rule, match_words, regex_source, rule_tokens};
use crate::js;
use serde_json::{Map, Value};
use std::cell::Cell;

/// The most marks of one trace.
const MAX_MARKS: usize = 64;

/// A place that a decision stands on, in UTF-16 units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mark {
    /// In the words joined by single spaces: from and to, the role, and the number of the group for the role `group`.
    Words {
        from: usize,
        to: usize,
        role: &'static str,
        group: Option<usize>,
    },
    /// One character of the text that a reader read.
    Text { at: usize, role: &'static str },
}

/// What decided: `allow`, `block`, `any`, `programs`, `none`, `check` or `reader`; the index of the rule in its list; and
/// the marks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trace {
    pub by: &'static str,
    pub at: Option<usize>,
    pub marks: Vec<Mark>,
}

impl Trace {
    pub fn new(by: &'static str, at: Option<usize>, marks: Vec<Mark>) -> Trace {
        Trace { by, at, marks }
    }

    /// The form of the JavaScript, for the page and the recorded answers.
    pub fn to_json(&self) -> Value {
        let marks: Vec<Value> = self.marks.iter().map(Mark::to_json).collect();
        Value::from(Map::from_iter([
            ("by".to_owned(), self.by.into()),
            ("at".to_owned(), self.at.into()),
            ("marks".to_owned(), marks.into()),
        ]))
    }
}

impl Mark {
    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        match self {
            Mark::Words { from, to, role, group } => {
                object.insert("from".to_owned(), (*from).into());
                object.insert("to".to_owned(), (*to).into());
                object.insert("role".to_owned(), (*role).into());
                if let Some(group) = group {
                    object.insert("g".to_owned(), (*group).into());
                }
            }
            Mark::Text { at, role } => {
                object.insert("c".to_owned(), (*at).into());
                object.insert("role".to_owned(), (*role).into());
            }
        }
        object.into()
    }
}

thread_local! {
    static MARKING: Cell<bool> = const { Cell::new(false) };
}

/// Runs work, which decides, with marking on: each decision made in it gets a trace. A decision never waits, so the flag
/// is set for the call alone, and it is given back after, also when work panics.
pub fn marked<T>(work: impl FnOnce() -> T) -> T {
    struct Outer(bool);
    impl Drop for Outer {
        fn drop(&mut self) {
            MARKING.set(self.0);
        }
    }
    let _outer = Outer(MARKING.replace(true));
    work()
}

/// The trace that `make` gives, while marking is on.
pub fn trace_when_marking(make: impl FnOnce() -> Trace) -> Option<Trace> {
    MARKING.get().then(make)
}

/// A refusal of a check with the indexes of the words it refuses, and the place of the refused character in the first of
/// them, while marking is on; else the refusal itself.
pub fn with_at(refusal: Refusal, at: Vec<usize>, character: Option<usize>) -> Refusal {
    if !MARKING.get() {
        return refusal;
    }
    Refusal {
        at: Some(at),
        character: character.or(refusal.character),
        ..refusal
    }
}

/// The trace of a refusal of a reader: the place of the character it refuses, when the error has one.
pub fn reader_trace(error: &AllowError) -> Trace {
    let mark = error.at.map(|at| Mark::Text { at, role: "refuse" });
    Trace::new("reader", None, mark.into_iter().collect())
}

/// The start and the end of each word in the words joined by single spaces.
fn joined_places(words: &[String]) -> Vec<(usize, usize)> {
    let mut at = 0;
    let places = words.iter().map(|word| {
        let start = at;
        at += js::len(word) + 1;
        (start, at - 1)
    });
    places.collect()
}

fn mark((from, to): (usize, usize), role: &'static str) -> Mark {
    Mark::Words {
        from,
        to,
        role,
        group: None,
    }
}

/// The marks of the words of a rule that decided: a word that it names gets `role`, every other word `wild`.
pub fn word_marks(words: &[String], named: &[bool], role: &'static str) -> Vec<Mark> {
    let places = joined_places(words).into_iter().take(MAX_MARKS).enumerate();
    let role_of = |i| if named.get(i) == Some(&true) { role } else { "wild" };
    places.map(|(i, place)| mark(place, role_of(i))).collect()
}

/// The marks of the words that a check refuses; with the place of a character, only that character of the first of them.
fn refuse_marks(words: &[String], refusal: &Refusal) -> Vec<Mark> {
    let Some(at) = &refusal.at else {
        return Vec::new();
    };
    let places = joined_places(words);
    let Some(character) = refusal.character else {
        let refused = at.iter().take(MAX_MARKS).filter_map(|i| places.get(*i));
        return refused.map(|place| mark(*place, "refuse")).collect();
    };
    let Some((word, (start, _))) = at.first().and_then(|i| Some((words.get(*i)?, places.get(*i)?))) else {
        return Vec::new();
    };
    let from = start + character;
    let mut place = 0;
    let wide = word.chars().any(|c| {
        let here = place == character;
        place += c.len_utf16();
        here && c.len_utf16() == 2
    });
    vec![mark((from, from + if wide { 2 } else { 1 }), "refuse")]
}

/// The trace of a refusal of a check on the words, made under the rule at index `at`.
pub fn refusal_trace(words: &[String], refusal: &Refusal, at: Option<usize>) -> Trace {
    Trace::new("check", at, refuse_marks(words, refusal))
}

/// The marks of the groups of a regex rule that decided on the words; a group that took nothing has none.
fn group_marks(source: &str, words: &[String]) -> Vec<Mark> {
    let places = group_places(source, &words.join(" ")).unwrap_or_default();
    let taken = places
        .into_iter()
        .enumerate()
        .filter_map(|(n, place)| Some((n + 1, place.filter(|(from, to)| from != to)?)));
    let marks = taken.map(|(group, (from, to))| Mark::Words {
        from,
        to,
        role: "group",
        group: Some(group),
    });
    marks.collect()
}

/// The marks of a rule that allowed the words: those of what it names, and for a regex rule those of its groups. `named`
/// is None for a rule of `decide`, which names nothing: a word rule then names its literal words, a regex rule none.
pub(super) fn rule_marks(words: &[String], rule: &str, named: Option<&[bool]>) -> Vec<Mark> {
    if is_regex_rule(rule) {
        let mut marks = word_marks(words, named.unwrap_or_default(), "match");
        marks.extend(group_marks(regex_source(rule), words));
        marks.truncate(MAX_MARKS);
        return marks;
    }
    if let Some(named) = named {
        return word_marks(words, named, "match");
    }
    let literal = match_words(words, &rule_tokens(rule)).unwrap_or_default().literal;
    let named: Vec<bool> = (0..words.len()).map(|i| literal.contains(&i)).collect();
    word_marks(words, &named, "match")
}

/// The marks of a block rule that matched the words: for a word rule the words it names as `block` and the others as
/// `wild`; for a regex rule, tried as `tried`, one mark over all the words and the marks of its groups.
pub(crate) fn block_marks(words: &[String], tried: Option<&str>, named: &[bool]) -> Vec<Mark> {
    let Some(tried) = tried else {
        return word_marks(words, named, "block");
    };
    let mut marks = vec![mark((0, js::len(&words.join(" "))), "block")];
    marks.extend(group_marks(regex_source(tried), words));
    marks.truncate(MAX_MARKS);
    marks
}
