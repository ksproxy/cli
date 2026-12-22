//! `hideSecrets` of src/kinds/engines/http.js: every place of a text that a secret covers, hidden.

use crate::js;
use std::collections::{HashMap, HashSet};

const HIDDEN: &str = "[hidden]";

/// The least length, in UTF-16 units, of a line of a value that is hidden by itself: a shorter one, such as a brace, is
/// in too many other texts.
const LEAST_LINE: usize = 8;

/// The lines of a value of more than one line, such as a key of a file, that are hidden by themselves: a program may
/// show one line alone, also without its indent. A line of blanks alone is none.
fn lines_of(value: &str) -> Vec<&str> {
    if !value.contains('\n') {
        return Vec::new();
    }
    // A "\r" is part of the line end only where a "\n" follows it.
    let mut pieces: Vec<&str> = value.split('\n').collect();
    let last = pieces.len() - 1;
    for piece in &mut pieces[..last] {
        *piece = piece.strip_suffix('\r').unwrap_or(piece);
    }
    pieces
        .into_iter()
        .flat_map(|line| [line, js::trim(line)])
        .filter(|line| js::len(line) >= LEAST_LINE && !js::trim(line).is_empty())
        .collect()
}

/// The keys of longer lines. Lines that start alike are told apart by them, where a short key would try each of them at
/// every place.
const MIDDLE_KEY: usize = 16;
const LONG_KEY: usize = 32;

/// Adds a hit, as part of the one before it where the two overlap, so that a text full of hits keeps few spans.
fn add_span(spans: &mut Vec<(usize, usize)>, from: usize, to: usize) {
    match spans.last_mut() {
        Some((start, end)) if (*start..*end).contains(&from) => *end = (*end).max(to),
        _ => spans.push((from, to)),
    }
}

/// Lines by a key of one length, each with the place of the key in it.
struct Keyed<'a> {
    length: usize,
    lines: HashMap<&'a [u8], Vec<(&'a [u8], usize)>>,
}

impl<'a> Keyed<'a> {
    fn new(length: usize) -> Self {
        Keyed {
            length,
            lines: HashMap::new(),
        }
    }

    fn add(&mut self, line: &'a str) {
        let blanks = line.len() - js::trim_start(line).len();
        let skip = blanks.min(line.len() - self.length);
        let key = &line.as_bytes()[skip..skip + self.length];
        self.lines.entry(key).or_default().push((line.as_bytes(), skip));
    }

    fn find(&self, text: &[u8], spans: &mut Vec<(usize, usize)>) {
        if self.lines.is_empty() {
            return;
        }
        for (at, key) in text.windows(self.length).enumerate() {
            for &(line, skip) in self.lines.get(key).into_iter().flatten() {
                if at >= skip && text[at - skip..].starts_with(line) {
                    add_span(spans, at - skip, at - skip + line.len());
                }
            }
        }
    }
}

/// Adds to `spans` every place of the lines in the text. A value can have thousands of lines, so the text is read once
/// for each length of key: the lines are kept by some of their bytes, after the blanks that they start with (as far as
/// the line is long enough), and each place of the text is looked up among them. A key of blanks alone would stand at
/// every place of a long run of blanks, with every line of an indented value under it.
fn find_lines(text: &[u8], lines: &HashSet<&str>, spans: &mut Vec<(usize, usize)>) {
    let mut keyed = [Keyed::new(LEAST_LINE), Keyed::new(MIDDLE_KEY), Keyed::new(LONG_KEY)];
    for &line in lines {
        // A line of 8 UTF-16 units has at least 8 bytes.
        if let Some(of) = keyed.iter_mut().rev().find(|of| line.len() >= of.length) {
            of.add(line);
        }
    }
    for of in &keyed {
        of.find(text, spans);
    }
}

/// Adds to `spans` every place of the value, also where two overlap. The text is read once, whatever the value holds:
/// after a hit the search goes on with the longest start of the value that the hit ends with (Knuth, Morris and Pratt).
fn find_value(text: &str, value: &str, spans: &mut Vec<(usize, usize)>) {
    // A value that is not there, as most are not, costs one quick search.
    let Some(first) = text.find(value) else {
        return;
    };
    let (text, value) = (text.as_bytes(), value.as_bytes());
    // For each start of the value: the length of its longest own start that it also ends with.
    let mut again = vec![0; value.len()];
    let mut matched = 0;
    for at in 1..value.len() {
        while matched > 0 && value[at] != value[matched] {
            matched = again[matched - 1];
        }
        matched += usize::from(value[at] == value[matched]);
        again[at] = matched;
    }
    matched = 0;
    for (at, &byte) in text.iter().enumerate().skip(first) {
        while matched > 0 && byte != value[matched] {
            matched = again[matched - 1];
        }
        matched += usize::from(byte == value[matched]);
        if matched == value.len() {
            add_span(spans, at + 1 - matched, at + 1);
            matched = again[matched - 1];
        }
    }
}

/// Every occurrence of every value is found in the text as it came, also where two overlap, and each run of covered
/// characters becomes one `[hidden]`; two occurrences that only touch give two. So a value that overlaps another never
/// leaves the rest of that one in clear, and a `[hidden]` that was put in is never looked at again. `lines` false, for
/// the first of two passes over a text that is cleaned in between, hides whole values only: a line that is taken alone
/// there would keep the whole value from being found after the cleaning.
pub fn hide_secrets<S: AsRef<str>>(text: &str, values: &[S], lines: bool) -> String {
    let mut spans = Vec::new();
    if lines {
        let all: HashSet<&str> = values.iter().flat_map(|v| lines_of(v.as_ref())).collect();
        find_lines(text.as_bytes(), &all, &mut spans);
    }
    let distinct: HashSet<&str> = values.iter().map(AsRef::as_ref).filter(|v| !v.is_empty()).collect();
    // Text is UTF-8, so a hit of the bytes of a text starts and ends between characters.
    for value in distinct {
        find_value(text, value, &mut spans);
    }
    spans.sort_by_key(|&(start, _)| start);
    let Some(&(mut start, mut end)) = spans.first() else {
        return text.to_owned();
    };
    let mut out = String::new();
    let mut shown = 0;
    for &(from, to) in &spans {
        if from < end {
            end = end.max(to);
        } else {
            out.push_str(&text[shown..start]);
            out.push_str(HIDDEN);
            shown = end;
            (start, end) = (from, to);
        }
    }
    out.push_str(&text[shown..start]);
    out.push_str(HIDDEN);
    out.push_str(&text[end..]);
    out
}

#[cfg(test)]
mod tests;
