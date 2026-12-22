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
    value
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .flat_map(|line| [line, js::trim(line)])
        .filter(|line| js::len(line) >= LEAST_LINE && !js::trim(line).is_empty())
        .collect()
}

/// Adds to `spans` every place of the lines in the text. A value can have thousands of lines, so the text is read once:
/// the lines are kept by `LEAST_LINE` of their bytes, after the blanks that they start with (as far as the line is long
/// enough), and each place of the text is looked up among them. A key of blanks alone would stand at every place of a
/// long run of blanks, with every line of an indented value under it.
fn find_lines(text: &[u8], lines: &HashSet<&str>, spans: &mut Vec<(usize, usize)>) {
    if lines.is_empty() {
        return;
    }
    let mut by_key: HashMap<&[u8], Vec<(&[u8], usize)>> = HashMap::new();
    for line in lines {
        let blanks = line.len() - js::trim_start(line).len();
        let skip = blanks.min(line.len().saturating_sub(LEAST_LINE));
        let key = &line.as_bytes()[skip..(skip + LEAST_LINE).min(line.len())];
        by_key.entry(key).or_default().push((line.as_bytes(), skip));
    }
    // A line of 8 UTF-16 units has at least 8 bytes.
    for (at, key) in text.windows(LEAST_LINE).enumerate() {
        for &(line, skip) in by_key.get(key).into_iter().flatten() {
            if at >= skip && text[at - skip..].starts_with(line) {
                spans.push((at - skip, at - skip + line.len()));
            }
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
    for value in distinct {
        let step = value.chars().next().map_or(1, char::len_utf8);
        let mut from = 0;
        while let Some(found) = text[from..].find(value) {
            let at = from + found;
            spans.push((at, at + value.len()));
            from = at + step;
        }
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
