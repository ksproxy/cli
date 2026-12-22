//! src/spans.js: the places in a call, as the log keeps it, that made its decision, in UTF-16 units of the logged text,
//! for a highlight worked out when a line is shown. They come from the trace of a decision, whose marks are in the words
//! joined by single spaces, or, for `Mark::Text`, in the text that the reader read. Offsets only: never a text, a rule or
//! an index of a rule. Nothing here writes to the log.

use crate::allowlist::{Mark, Trace};
use crate::js;
use crate::text::clip;
use serde_json::{Map, Value};
use std::collections::HashSet;

/// The most spans of one decision.
pub const MAX_SPANS: usize = 32;
/// How the log clips a command, and each of the first 50 arguments.
const COMMAND_CLIP: usize = 2000;
const ARG_CLIP: usize = 500;
const MAX_ARGS: usize = 50;
/// The roles of a span.
pub const SPAN_ROLES: [&str; 5] = ["match", "wild", "group", "block", "refuse"];

/// The kept length of a text clipped to `max`: all of it, or `max - 1` before the `…`.
fn kept_of(length: usize, max: usize) -> usize {
    if length <= max { length } else { max - 1 }
}

/// A word: where it starts in the logged text, its length, and how many of its units the logged text keeps as they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordPlace {
    pub at: usize,
    pub length: usize,
    pub kept: usize,
}

impl WordPlace {
    fn new(at: usize, length: usize, kept: usize) -> WordPlace {
        WordPlace {
            at,
            length,
            kept: length.min(kept),
        }
    }
}

/// The logged text of a call with the places of its words. `raw_kept`: how many units of the text that a reader read the
/// log keeps, None when it keeps none as they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    pub text: String,
    pub words: Vec<WordPlace>,
    pub raw_kept: Option<usize>,
}

/// The words of a command of ssh, local and command: the runs of characters other than space and tab.
pub fn command_places(command: &str) -> Places {
    let raw_kept = kept_of(js::len(command), COMMAND_CLIP);
    let mut words = Vec::new();
    let mut at = 0;
    for word in command.split([' ', '\t']) {
        let length = js::len(word);
        if length > 0 {
            words.push(WordPlace::new(at, length, raw_kept.saturating_sub(at)));
        }
        at += length + 1;
    }
    Places {
        text: clip(command, COMMAND_CLIP),
        words,
        raw_kept: Some(raw_kept),
    }
}

/// The arguments of a kubernetes call: the first 50, each clipped, joined by single spaces; one after the 50th keeps
/// nothing.
pub fn args_places(args: &[String]) -> Places {
    let shown: Vec<String> = args.iter().take(MAX_ARGS).map(|arg| clip(arg, ARG_CLIP)).collect();
    let mut at = 0;
    let words = args.iter().enumerate().map(|(i, arg)| {
        let length = js::len(arg);
        let Some(shown) = shown.get(i) else {
            return WordPlace::new(at, length, 0);
        };
        let place = WordPlace::new(at, length, kept_of(length, ARG_CLIP));
        at += js::len(shown) + 1;
        place
    });
    Places {
        words: words.collect(),
        text: shown.join(" "),
        raw_kept: None,
    }
}

/// The words of an http request (the method, each segment of the path with its `/`, then `+body`) in `text`, the request
/// as the log shows it: the method clipped to 20, the path as written clipped to 512, the query, then ` +body`.
pub fn request_places(method: &str, path: &str, has_body: bool, text: &str) -> Places {
    let method_length = js::len(method);
    let path_units: Vec<u16> = path.encode_utf16().collect();
    let mut words = vec![WordPlace::new(0, method_length, kept_of(method_length, 20))];
    let path_at = method_length.min(20) + 1;
    let path_kept = kept_of(path_units.len(), 512);
    if path != "/" && !path.is_empty() {
        // The first word starts with the path, also when that has no `/` there.
        let slash = |(i, unit): (usize, &u16)| (i > 0 && *unit == u16::from(b'/')).then_some(i);
        let starts: Vec<usize> = std::iter::once(0)
            .chain(path_units.iter().enumerate().filter_map(slash))
            .collect();
        let ends = starts.iter().skip(1).copied().chain([path_units.len()]);
        for (start, end) in starts.iter().zip(ends) {
            words.push(WordPlace::new(
                path_at + start,
                end - start,
                path_kept.saturating_sub(*start),
            ));
        }
    }
    if has_body {
        words.push(WordPlace::new(js::len(text).saturating_sub(5), 5, 5));
    }
    Places {
        text: text.to_owned(),
        words,
        raw_kept: None,
    }
}

/// The words of a SQL statement, which the log keeps whole. `words` holds where each word starts in the text and its
/// length, in UTF-16 units, from the reader of the dialect; none for a statement that it refuses.
///
/// An error for a list that is not of this text: a start that is not after the one before it, past the end or inside a
/// character, or a length that is 0 or cannot be. A word may reach past the next start or the end: the reader gives an unquoted
/// word in lower case, and `İ` is one unit longer there.
pub fn statement_places(text: &str, words: &[(usize, usize)]) -> Result<Places, String> {
    let starts: HashSet<usize> = text
        .chars()
        .scan(0, |at, c| {
            let start = *at;
            *at += c.len_utf16();
            Some(start)
        })
        .collect();
    let size = js::len(text);
    let mut before = None;
    for (at, length) in words {
        // Lower case at most doubles what is left of the text.
        let fits = starts.contains(at) && (1..=2 * (size - at)).contains(length);
        if !fits || before.is_some_and(|before| before >= *at) {
            return Err(format!(
                "no word of the statement can stand at {at} with the length {length}"
            ));
        }
        before = Some(*at);
    }
    Ok(Places {
        text: text.to_owned(),
        words: words
            .iter()
            .map(|(at, length)| WordPlace::new(*at, *length, *length))
            .collect(),
        raw_kept: Some(size),
    })
}

/// A place in the logged text to highlight; `group` is the number of the group for the role `group`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub from: usize,
    pub to: usize,
    pub role: &'static str,
    pub group: Option<usize>,
}

impl Span {
    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        object.insert("from".to_owned(), self.from.into());
        object.insert("to".to_owned(), self.to.into());
        object.insert("role".to_owned(), self.role.into());
        if let Some(group) = self.group {
            object.insert("g".to_owned(), group.into());
        }
        object.into()
    }
}

/// A place of the joined words in the logged text, or None when the log does not keep it as it is. `starts` holds the
/// start of each word in the joined words: the word that holds the place is the last one that starts at or before it.
fn logged_place(places: &Places, starts: &[usize], place: usize) -> Option<usize> {
    let i = starts.partition_point(|start| *start <= place).saturating_sub(1);
    let word = places.words.get(i)?;
    let inside = place.checked_sub(*starts.get(i)?)?;
    (inside <= word.kept).then_some(word.at + inside)
}

/// One mark in the logged text, or None when the log does not keep all of it.
fn span_of(places: &Places, starts: &[usize], mark: &Mark) -> Option<Span> {
    match *mark {
        Mark::Text { at, role } => {
            let mut place = 0;
            let wide = places.text.chars().any(|c| {
                let here = place == at;
                place += c.len_utf16();
                here && c.len_utf16() == 2
            });
            let to = at + if wide { 2 } else { 1 };
            (to <= places.raw_kept?).then_some(Span {
                from: at,
                to,
                role,
                group: None,
            })
        }
        Mark::Words { from, to, role, group } => {
            let from = logged_place(places, starts, from)?;
            let to = logged_place(places, starts, to)?;
            (from < to).then_some(Span { from, to, role, group })
        }
    }
}

/// The spans of a call in its logged text, from the trace of its decision: each mark in the logged text, sorted, one span
/// for marks of one role (not `group`) with only spaces and tabs between them, the same span once, at most MAX_SPANS.
/// None at all without marks, and when `word_places`, which the kind gives, has no places for the call.
pub fn spans_of(word_places: impl FnOnce() -> Option<Places>, trace: Option<&Trace>) -> Vec<Span> {
    let Some(trace) = trace.filter(|trace| !trace.marks.is_empty()) else {
        return Vec::new();
    };
    let Some(places) = word_places() else {
        return Vec::new();
    };
    let mut at = 0;
    let starts: Vec<usize> = places
        .words
        .iter()
        .map(|word| {
            let start = at;
            at += word.length + 1;
            start
        })
        .collect();
    let mut spans: Vec<Span> = trace
        .marks
        .iter()
        .filter_map(|mark| span_of(&places, &starts, mark))
        .collect();
    spans.sort_by_key(|span| (span.from, span.to));
    let text: Vec<u16> = places.text.encode_utf16().collect();
    let blank = |from: usize, to: usize| {
        let between = text.get(from..to).unwrap_or_default();
        between.iter().all(|unit| matches!(*unit, 32 | 9))
    };
    let mut kept: Vec<Span> = Vec::new();
    for span in spans {
        let last = kept
            .last_mut()
            .filter(|last| last.role == span.role && last.group == span.group);
        match last {
            Some(last) if last.from == span.from && last.to == span.to => {}
            Some(last) if span.group.is_none() && span.from >= last.to && blank(last.to, span.from) => {
                last.to = span.to;
            }
            _ => kept.push(span),
        }
    }
    kept.truncate(MAX_SPANS);
    kept
}

#[cfg(test)]
mod tests;
