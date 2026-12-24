//! What the warnings read from the source of a regex rule, unit by unit as the JavaScript reads it.

use super::Dialect;
use super::reader::{ascii, small_hex, string, touched_number, units, uuid_end};
use ksp_base::allowlist::group_places;
use ksp_base::js;

/// The index of the "]" that ends the character class opened at `start`, or the end of the source.
fn class_end(source: &[u16], start: usize) -> usize {
    let mut j = start + 1;
    while j < source.len() && ascii(source, j) != Some(']') {
        j += if ascii(source, j) == Some('\\') { 2 } else { 1 };
    }
    j.min(source.len())
}

/// What a character class can match: a quote, a space, and something else.
#[derive(Default)]
struct Reach {
    quote: bool,
    space: bool,
    other: bool,
}

impl Reach {
    fn add(&mut self, low: u16, high: u16) {
        let (quote, space) = (u16::from(b'\''), u16::from(b' '));
        self.quote |= low <= quote && quote <= high;
        self.space |= low <= space && space <= high;
        self.other |= low != high || (low != space && low != quote);
    }
}

fn class_reach(body: &[u16]) -> Reach {
    let mut reach = Reach::default();
    let mut j = 0;
    // The next character, after the "\" of an escape.
    let next = |j: &mut usize| {
        let skip = usize::from(ascii(body, *j) == Some('\\'));
        let unit = body.get(*j + skip).copied();
        *j += skip + 1;
        unit
    };
    while j < body.len() {
        let escaped = ascii(body, j) == Some('\\');
        let Some(low) = next(&mut j) else {
            reach.other = true;
            continue;
        };
        match char::from_u32(u32::from(low)) {
            Some('S' | 'W' | 'D') if escaped => {
                reach = Reach {
                    quote: true,
                    space: true,
                    other: true,
                };
            }
            Some('s') if escaped => reach.space = true,
            Some('d' | 'w') if escaped => reach.other = true,
            _ if ascii(body, j) == Some('-') && j + 1 < body.len() => {
                j += 1;
                match next(&mut j) {
                    Some(high) => reach.add(low, high),
                    None => reach.other = true,
                }
            }
            _ => reach.add(low, low),
        }
    }
    reach
}

/// Whether an atom that ends at `end` is repeated with no upper bound: "*", "+" or "{n,}".
fn unbounded(source: &[u16], end: usize) -> bool {
    match ascii(source, end) {
        Some('*' | '+') => true,
        Some('{') => {
            let mut j = end + 1;
            while ascii(source, j).is_some_and(|c| c.is_ascii_digit()) {
                j += 1;
            }
            ascii(source, j) == Some(',') && ascii(source, j + 1) == Some('}')
        }
        _ => false,
    }
}

/// Whether a pattern can match across words of a statement: a negated class "[^...]" that does not hold a single quote,
/// or a wide atom repeated with no upper bound.
pub fn wide_pattern(source: &str) -> bool {
    let source = units(source);
    let mut groups: Vec<bool> = Vec::new();
    let mut i = 0;
    while i < source.len() {
        let ch = ascii(&source, i);
        let mut end = i + 1;
        let mut wide = ch == Some('.');
        match ch {
            Some('\\') => {
                wide = matches!(ascii(&source, i + 1), Some('S' | 'W' | 'D'));
                end = i + 2;
            }
            Some('[') => {
                let close = class_end(&source, i);
                let body = source.get(i + 1..close).unwrap_or_default();
                let negated = ascii(body, 0) == Some('^');
                if negated && !body.contains(&u16::from(b'\'')) {
                    return true;
                }
                let reach = class_reach(if negated { &[] } else { body });
                wide = reach.quote || (reach.space && reach.other);
                end = close + 1;
            }
            Some('(') => groups.push(false),
            Some(')') => wide = groups.pop() == Some(true),
            _ => {}
        }
        if wide {
            if unbounded(&source, end) {
                return true;
            }
            groups.iter_mut().for_each(|group| *group = true);
        }
        i = end;
    }
    false
}

/// A letter that has a small form other than itself; half a pair has none.
fn is_capital(unit: u16) -> bool {
    char::from_u32(u32::from(unit)).is_some_and(|c| {
        let text = c.to_string();
        js::lower(&text) != text
    })
}

/// The end of the escape of a pattern that starts at `i`, and the unit it matches as written, or None for a class, a
/// place, a backreference, a control or octal code and \u{...}.
fn escape_at(source: &[u16], i: usize, inside: bool, named: bool) -> (usize, Option<u16>) {
    let hex = |from: usize, count: usize| -> Option<u16> {
        let digits = source.get(from..from + count)?;
        let text: String = digits.iter().filter_map(|&u| char::from_u32(u32::from(u))).collect();
        let all = text.len() == count && text.bytes().all(|b| b.is_ascii_hexdigit());
        all.then(|| u16::from_str_radix(&text, 16).ok()).flatten()
    };
    let first = ascii(source, i + 1);
    match first {
        Some('x') if let Some(unit) = hex(i + 2, 2) => return (i + 4, Some(unit)),
        Some('u') if let Some(unit) = hex(i + 2, 4) => return (i + 6, Some(unit)),
        Some('c') if ascii(source, i + 2).is_some_and(|c| c.is_ascii_alphabetic()) => return (i + 3, None),
        Some(c) if c.is_ascii_digit() => {
            let mut end = i + 1;
            while ascii(source, end).is_some_and(|c| c.is_ascii_digit()) {
                end += 1;
            }
            return (end, None);
        }
        Some('u') if ascii(source, i + 2) == Some('{') => {
            let mut end = i + 3;
            while ascii(source, end).is_some_and(|c| c.is_ascii_hexdigit()) {
                end += 1;
            }
            end += usize::from(ascii(source, end) == Some('}'));
            return (end, None);
        }
        Some('k') if named && !inside => {
            let close = source.iter().skip(i).position(|&u| u == u16::from(b'>'));
            return (close.map_or(source.len(), |at| i + at + 1), None);
        }
        _ => {}
    }
    // The escapes that stand for a class or a place: with no flag u any other escaped capital matches that letter.
    let classes = if inside { "SWDswdb" } else { "SWDBswdb" };
    let unit = source.get(i + 1).copied();
    (i + 2, unit.filter(|_| !first.is_some_and(|c| classes.contains(c))))
}

/// Whether the class "[body]" (not negated) holds a capital as written, a letter or a range that holds one, whose small
/// letter it does not hold.
fn class_capitals(body: &[u16], named: bool) -> bool {
    // Each item: its unit, and whether it is a "-" written as it is.
    let mut items: Vec<(Option<u16>, bool)> = Vec::new();
    let mut j = 0;
    while j < body.len() {
        if ascii(body, j) == Some('\\') {
            let (end, unit) = escape_at(body, j, true, named);
            items.push((unit, false));
            j = end;
        } else {
            items.push((body.get(j).copied(), ascii(body, j) == Some('-')));
            j += 1;
        }
    }
    let mut written: Vec<u16> = Vec::new();
    let mut k = 0;
    while let Some(&(low, _)) = items.get(k) {
        match (items.get(k + 1), items.get(k + 2)) {
            (Some(&(_, true)), Some(&(high, _))) if let (Some(low), Some(high)) = (low, high) => {
                written.extend(low..=high);
                k += 3;
            }
            _ => {
                written.extend(low);
                k += 1;
            }
        }
    }
    // The small letters of the capitals: each must be in the class. One match asks for all of them that are one unit; a
    // small letter of more units is in the class when one of them is.
    let class = format!("[{}]", string(body));
    let holds = |text: &str| group_places(&format!("{class}*"), text).is_some();
    let holds_one = |text: &str| text.chars().any(|c| holds(&c.to_string()));
    let mut small = String::new();
    for unit in written.into_iter().filter(|&u| is_capital(u)) {
        let lower = js::lower(&string(&[unit]));
        if lower.chars().count() == 1 {
            small.push_str(&lower);
        } else if !holds_one(&lower) {
            return true;
        }
    }
    !holds(&small)
}

/// Stands in the source of a pattern for the $$ of cql, or for the "]]" inside a name of tsql, which ends nothing.
const PAIR_MARK: char = '\u{e000}';

fn is_unit(source: &[u16], at: usize, mark: char) -> bool {
    source.get(at).is_some_and(|&unit| u32::from(unit) == u32::from(mark))
}

/// The end of the two characters at `at` that are one mark in the dialect: `\$\$` in cql, two "]" in tsql, each escaped
/// or not.
fn pair_end(source: &[u16], at: usize, dialect: Dialect) -> Option<usize> {
    let escaped = |at: usize, mark: char| {
        (ascii(source, at) == Some('\\') && ascii(source, at + 1) == Some(mark)).then_some(at + 2)
    };
    let bracket = |at: usize| escaped(at, ']').or_else(|| (ascii(source, at) == Some(']')).then_some(at + 1));
    match dialect {
        Dialect::Cql => escaped(at, '$').and_then(|at| escaped(at, '$')),
        Dialect::Tsql => bracket(at).and_then(bracket),
        _ => None,
    }
}

/// The source of a pattern with one character, `PAIR_MARK`, for each mark of two characters of the dialect. A mark in a
/// character class, or behind a "\" that is escaped itself, is none.
fn pattern_marks(source: &str, dialect: Dialect) -> Vec<u16> {
    let source = units(source);
    let mut marked = Vec::with_capacity(source.len());
    let mut i = 0;
    while i < source.len() {
        if let Some(end) = pair_end(&source, i, dialect) {
            marked.extend(u16::try_from(u32::from(PAIR_MARK)));
            i = end;
            continue;
        }
        let escape = (ascii(&source, i) == Some('\\')).then_some(i + 2);
        let end = closed_class(&source, i).or(escape).unwrap_or(i + 1).min(source.len());
        marked.extend_from_slice(source.get(i..end).unwrap_or_default());
        i = end;
    }
    marked
}

/// The marks that open a quoted text of a statement in a pattern, with the mark that closes it.
fn pattern_quotes(dialect: Dialect) -> &'static [(char, char)] {
    match dialect {
        Dialect::Postgres => &[('\'', '\''), ('"', '"')],
        Dialect::Mysql => &[('\'', '\''), ('"', '"'), ('`', '`')],
        Dialect::Sqlite => &[('\'', '\''), ('"', '"'), ('`', '`'), ('[', ']')],
        Dialect::Cql => &[('\'', '\''), ('"', '"'), (PAIR_MARK, PAIR_MARK)],
        Dialect::Oracle => &[('\'', '\''), ('"', '"')],
        Dialect::Tsql => &[('\'', '\''), ('"', '"'), ('[', ']')],
    }
}

/// The length of `(?flags-flags:` or `(?<name>` at `i`, and what the flags say about the flag i.
fn group_open(source: &[u16], i: usize) -> (Option<bool>, usize) {
    if ascii(source, i + 1) != Some('?') {
        return (None, 1);
    }
    let letters = |mut at: usize| {
        let mut with_i = false;
        while let Some(c) = ascii(source, at).filter(char::is_ascii_lowercase) {
            with_i |= c == 'i';
            at += 1;
        }
        (at, with_i)
    };
    let (mut at, on) = letters(i + 2);
    let mut off = false;
    if ascii(source, at) == Some('-') {
        (at, off) = letters(at + 1);
    }
    if ascii(source, at) == Some(':') {
        let fold = if on { Some(true) } else { off.then_some(false) };
        return (fold, at + 1 - i);
    }
    let start = |c: char| c.is_ascii_alphabetic() || c == '_' || c == '$';
    if ascii(source, i + 2) == Some('<') && ascii(source, i + 3).is_some_and(start) {
        let mut end = i + 4;
        while ascii(source, end).is_some_and(|c| start(c) || c.is_ascii_digit()) {
            end += 1;
        }
        if ascii(source, end) == Some('>') {
            return (None, end + 1 - i);
        }
    }
    (None, 1)
}

/// Whether a regex rule's pattern writes a capital letter that only a quoted text can match: a capital counts outside a
/// quoted part that the pattern writes, outside a group that turns on the flag i, and outside a negated class; a class
/// counts when it holds a capital and not its small letter.
pub fn pattern_capitals(source: &str, dialect: Dialect) -> bool {
    let source = pattern_marks(source, dialect);
    let named = source.windows(4).any(|w| {
        ascii(w, 0) == Some('(')
            && ascii(w, 1) == Some('?')
            && ascii(w, 2) == Some('<')
            && !matches!(ascii(w, 3), Some('=' | '!'))
    });
    let quotes = pattern_quotes(dialect);
    let mut folded = vec![false];
    let mut quote: Option<u16> = None;
    let mut i = 0;
    while i < source.len() {
        let ch = ascii(&source, i);
        let folds = folded.last() != Some(&false);
        // The character that the pattern matches as written here, if any.
        let mut literal = None;
        match ch {
            Some('\\') => {
                let (end, unit) = escape_at(&source, i, false, named);
                literal = unit;
                i = end;
            }
            Some('[') => {
                let close = class_end(&source, i);
                let body = source.get(i + 1..close).unwrap_or_default();
                if quote.is_none() && !folds && ascii(body, 0) != Some('^') && class_capitals(body, named) {
                    return true;
                }
                i = close + 1;
            }
            Some('(') => {
                let (fold, length) = group_open(&source, i);
                folded.push(fold.unwrap_or(folds));
                i += length;
            }
            _ => {
                if ch == Some(')') {
                    folded.pop();
                }
                if ch == Some('|') {
                    quote = None;
                }
                if !ch.is_some_and(|c| "^$.*+?(){}|".contains(c)) {
                    literal = source.get(i).copied();
                }
                i += 1;
            }
        }
        let Some(unit) = literal else { continue };
        match quote {
            Some(close) => {
                if unit == close {
                    quote = None;
                }
            }
            None => {
                let opens = quotes.iter().find(|(open, _)| u32::from(*open) == u32::from(unit));
                if let Some((_, close)) = opens {
                    quote = u16::try_from(u32::from(*close)).ok();
                } else if is_capital(unit) && folded.last() == Some(&false) {
                    return true;
                }
            }
        }
    }
    false
}

/// The end of a character class of a pattern that is closed, as `\[(?:\\.|[^\]\\])*\]` takes it.
fn closed_class(source: &[u16], at: usize) -> Option<usize> {
    if ascii(source, at) != Some('[') {
        return None;
    }
    let mut j = at + 1;
    loop {
        match ascii(source, j) {
            Some(']') => return Some(j + 1),
            Some('\\') if j + 1 < source.len() => j += 2,
            Some('\\') => return None,
            _ if j < source.len() => j += 1,
            _ => return None,
        }
    }
}

/// The end of a quoted part that a pattern writes: the mark that opens it, escaped or not (an open "[" is always
/// escaped), what it holds, and the mark that closes it when it is there; "|" ends it.
fn quoted_part(source: &[u16], at: usize, (open, close): (char, char)) -> Option<usize> {
    let escaped = ascii(source, at) == Some('\\') && is_unit(source, at + 1, open);
    let mut j = if escaped {
        at + 2
    } else if open != '[' && is_unit(source, at, open) {
        at + 1
    } else {
        return None;
    };
    loop {
        if let Some(end) = closed_class(source, j) {
            j = end;
            continue;
        }
        match ascii(source, j) {
            Some('\\') if j + 1 < source.len() && !is_unit(source, j + 1, close) => j += 2,
            Some('\\' | '|') => break,
            _ if is_unit(source, j, close) => break,
            _ if j < source.len() => j += 1,
            _ => break,
        }
    }
    if is_unit(source, j, close) {
        j += 1;
    } else if ascii(source, j) == Some('\\') && is_unit(source, j + 1, close) {
        j += 2;
    }
    Some(j)
}

fn word_unit(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The end of `{[0-9,]*}` at `at`.
fn count(source: &[u16], at: usize) -> Option<usize> {
    if ascii(source, at) != Some('{') {
        return None;
    }
    let mut j = at + 1;
    while ascii(source, j).is_some_and(|c| c.is_ascii_digit() || c == ',') {
        j += 1;
    }
    (ascii(source, j) == Some('}')).then_some(j + 1)
}

/// A letter, a class or an escape that may stand for a letter or a quote, with the characters right after it.
fn letter_part(source: &[u16], at: usize) -> Option<usize> {
    let escape = |c: char| word_unit(c) && !"bfnrstv".contains(c);
    let mut j = if let Some(end) = closed_class(source, at) {
        end
    } else if ascii(source, at) == Some('\\') && ascii(source, at + 1).is_some_and(escape) {
        at + 2
    } else if ascii(source, at).is_some_and(|c| c.is_ascii_alphabetic() || c == '_') {
        at + 1
    } else {
        return None;
    };
    loop {
        if ascii(source, j).is_some_and(|c| word_unit(c) || "*+?)".contains(c)) {
            j += 1;
        } else if let Some(end) = count(source, j) {
            j = end;
        } else {
            return Some(j);
        }
    }
}

/// Whether a regex rule's pattern writes a name that the reader takes only in quotes, as its number touches a word:
/// digits and then letters as plain characters, outside a quoted part that the pattern writes.
pub fn pattern_number_name(source: &str, dialect: Dialect) -> bool {
    let source = pattern_marks(source, dialect);
    let quotes = pattern_quotes(dialect);
    // A uuid of cql, one word though it stands without quotes.
    let uuid = |at: usize| {
        let end = uuid_end(&source, at, small_hex).filter(|_| dialect == Dialect::Cql)?;
        let goes_on = |c: char| c.is_ascii_digit() || c.is_ascii_lowercase() || c == '_';
        (!ascii(&source, end).is_some_and(goes_on)).then_some(end)
    };
    let mut i = 0;
    while i < source.len() {
        let quoted = quotes.iter().find_map(|&pair| quoted_part(&source, i, pair));
        if let Some(end) = quoted.or_else(|| uuid(i)).or_else(|| letter_part(&source, i)) {
            i = end;
        } else if ascii(&source, i) == Some('\\') && i + 1 < source.len() {
            i += 2;
        } else if let Some(end) = count(&source, i) {
            i = end;
        } else if ascii(&source, i).is_some_and(|c| c.is_ascii_digit()) {
            let mut end = i + 1;
            while ascii(&source, end).is_some_and(word_unit) {
                end += 1;
            }
            // Without a last character that may be left out.
            if matches!(ascii(&source, end), Some('?' | '*' | '{')) {
                end -= 1;
            }
            if end == i {
                i += 1;
                continue;
            }
            let run = source.get(i..end).unwrap_or_default();
            if touched_number(run, 0, dialect).is_some() {
                return true;
            }
            i = end;
        } else {
            i += 1;
        }
    }
    false
}
