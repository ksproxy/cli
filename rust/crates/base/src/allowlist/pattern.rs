//! How the text of a pattern is read: its escapes, groups, classes and repeats. Text is UTF-16 units here, one unit a
//! time, as the pattern itself is read without the flag `u`.

use std::collections::{HashMap, HashSet};

/// What opens a look-around.
pub const LOOKAROUNDS: [&str; 4] = ["(?=", "(?!", "(?<=", "(?<!"];

pub(super) fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Whether the text holds `ascii` from position `at` on.
pub(super) fn holds(text: &[u16], at: usize, ascii: &str) -> bool {
    text.get(at..)
        .is_some_and(|rest| rest.len() >= ascii.len() && ascii.bytes().zip(rest).all(|(b, u)| u16::from(b) == *u))
}

pub(super) fn find(text: &[u16], ascii: &str) -> bool {
    (0..text.len()).any(|at| holds(text, at, ascii))
}

/// Whether the unit at `at` is the ASCII character.
pub(super) fn is(text: &[u16], at: usize, ch: char) -> bool {
    text.get(at).is_some_and(|u| u32::from(*u) == ch as u32)
}

/// The unit at `at` as an ASCII character, or NUL for another one and past the end: no caller asks for NUL.
pub(super) fn ascii(text: &[u16], at: usize) -> char {
    text.get(at)
        .and_then(|u| u8::try_from(*u).ok())
        .filter(u8::is_ascii)
        .map_or('\0', char::from)
}

/// How many units from `at` on, at most `most`, pass the test.
fn run(text: &[u16], at: usize, most: usize, test: impl Fn(char) -> bool) -> usize {
    (0..most).take_while(|n| test(ascii(text, at + n))).count()
}

fn digits(text: &[u16], at: usize) -> usize {
    run(text, at, usize::MAX, |c| c.is_ascii_digit())
}

/// The length of a repeat in braces at `at`, `{2}`, `{2,}` or `{2,3}`, or 0.
pub(super) fn counted(text: &[u16], at: usize) -> usize {
    if !is(text, at, '{') {
        return 0;
    }
    let least = digits(text, at + 1);
    if least == 0 {
        return 0;
    }
    let mut end = at + 1 + least;
    if is(text, end, ',') {
        end += 1 + digits(text, end + 1);
    }
    if is(text, end, '}') { end + 1 - at } else { 0 }
}

/// The length of the repeat at `at`, without the `?` that makes it take little, or 0.
pub(super) fn repeat_at(text: &[u16], at: usize) -> usize {
    if matches!(ascii(text, at), '*' | '+' | '?') {
        1
    } else {
        counted(text, at)
    }
}

/// The length of the repeat at `at` with its `?`, or 0.
pub(super) fn lazy_repeat_at(text: &[u16], at: usize) -> usize {
    match repeat_at(text, at) {
        0 => 0,
        length => length + usize::from(is(text, at + length, '?')),
    }
}

/// The length of a repeat at `at` that allows zero times, without the `?` that makes it take little, or 0: `?`, `*`, or
/// braces whose least count is 0.
pub(super) fn zero_times(text: &[u16], at: usize) -> usize {
    match ascii(text, at) {
        '?' | '*' => 1,
        '{' => {
            let length = counted(text, at);
            let zeros = run(text, at + 1, usize::MAX, |c| c == '0');
            if zeros > 0 && zeros == digits(text, at + 1) {
                length
            } else {
                0
            }
        }
        _ => 0,
    }
}

/// How often a repeat of the length that `repeat_at` gives lets what is before it match; once for no repeat. The
/// numbers are those of JavaScript, which has no largest one.
pub(super) fn repeat_counts(text: &[u16], at: usize, length: usize) -> (f64, f64) {
    if length == 0 {
        return (1.0, 1.0);
    }
    match ascii(text, at) {
        '?' => (0.0, 1.0),
        '*' => (0.0, f64::INFINITY),
        '+' => (1.0, f64::INFINITY),
        _ => {
            let number = |from: usize, length: usize| {
                let digits: String = (from..from + length).map(|i| ascii(text, i)).collect();
                digits.parse::<f64>().unwrap_or(f64::INFINITY)
            };
            let least = digits(text, at + 1);
            let comma = at + 1 + least;
            let min = number(at + 1, least);
            if !is(text, comma, ',') {
                return (min, min);
            }
            match digits(text, comma + 1) {
                0 => (min, f64::INFINITY),
                most => (min, number(comma + 1, most)),
            }
        }
    }
}

/// The length of a group name with its brackets at `at`, `<name>`, or 0. A name with other letters than those of ASCII is
/// not read.
fn name_at(text: &[u16], at: usize) -> usize {
    let first = ascii(text, at + 1);
    if !is(text, at, '<') || !(first.is_ascii_alphabetic() || matches!(first, '_' | '$')) {
        return 0;
    }
    let length = run(text, at + 1, usize::MAX, |c| {
        c.is_ascii_alphanumeric() || matches!(c, '_' | '$')
    });
    if is(text, at + 1 + length, '>') { length + 2 } else { 0 }
}

/// The length of the opener of the group at `at`, where a `(` stands: `(`, `(?:`, a look-around, a named group, and with
/// `flags` also a group with flags such as `(?i:`.
pub(super) fn group_opener(text: &[u16], at: usize, flags: bool) -> usize {
    if !is(text, at + 1, '?') {
        return 1;
    }
    if matches!(ascii(text, at + 2), ':' | '=' | '!') {
        return 3;
    }
    if is(text, at + 2, '<') {
        if matches!(ascii(text, at + 3), '=' | '!') {
            return 4;
        }
        return match name_at(text, at + 2) {
            0 => 1,
            length => 2 + length,
        };
    }
    if !flags {
        return 1;
    }
    match flags_at(text, at + 2) {
        Some((_, end)) => end - at,
        None => 1,
    }
}

/// The flags that a group turns on, with their `-` part and `:`, from `at` on: how many are turned on, and the end.
fn flags_at(text: &[u16], at: usize) -> Option<(usize, usize)> {
    let letters = |from| run(text, from, usize::MAX, |c| c.is_ascii_lowercase());
    let on = letters(at);
    let mut end = at + on;
    if is(text, end, '-') {
        end += 1 + letters(end + 1);
    }
    is(text, end, ':').then_some((on, end + 1))
}

/// Whether the group at `at` turns on the flag `m`, with which `^` and `$` also hold at a line break.
fn multiline_opener(text: &[u16], at: usize) -> bool {
    holds(text, at, "(?") && flags_at(text, at + 2).is_some_and(|(on, _)| (0..on).any(|n| is(text, at + 2 + n, 'm')))
}

/// Whether a group anywhere turns the flag `i` on or off.
pub(super) fn has_case_opener(text: &[u16]) -> bool {
    let turns_case = |at: &usize| {
        let letters = run(text, at + 2, usize::MAX, |c| c.is_ascii_lowercase() || c == '-');
        is(text, at + 2 + letters, ':') && (0..letters).any(|n| is(text, at + 2 + n, 'i'))
    };
    // The opener first: a count of the letters at every place would take quadratic time.
    (0..text.len())
        .filter(|at| holds(text, *at, "(?"))
        .any(|at| turns_case(&at))
}

/// The length of the escape at `at`, where a `\` stands: a hex, unicode or control escape with what follows it, an octal
/// one, or one unit; 1 at the end of the pattern.
pub(super) fn escape_at(text: &[u16], at: usize) -> usize {
    let hex = |from, most| run(text, from, most, |c| c.is_ascii_hexdigit());
    match ascii(text, at + 1) {
        'x' => 2 + hex(at + 2, 2),
        'u' if is(text, at + 2, '{') => {
            let end = at + 3 + hex(at + 3, usize::MAX);
            end + usize::from(is(text, end, '}')) - at
        }
        'u' => 2 + hex(at + 2, 4),
        'c' => 2 + run(text, at + 2, 1, |c| c.is_ascii_alphabetic()),
        '0'..='7' => 1 + run(text, at + 1, 3, |c| ('0'..='7').contains(&c)),
        _ => 1 + usize::from(at + 1 < text.len()),
    }
}

/// Whether the escape at `at` matches by the text around it: a word boundary, or a back reference.
pub(super) fn context_escape(text: &[u16], at: usize) -> bool {
    matches!(ascii(text, at + 1), 'b' | 'B' | '1'..='9') || holds(text, at + 1, "k<")
}

/// The end of the class that starts at `at`: the place of its `]`, or past the end when it has none.
pub(super) fn class_end(text: &[u16], at: usize) -> usize {
    let mut i = at + 1;
    while i < text.len() && !is(text, i, ']') {
        i += if is(text, i, '\\') { 2 } else { 1 };
    }
    i
}

/// A group: its `(`, the end of its opener, its `|` and its `)`, how often its repeat lets it match, and the place after
/// that repeat. `close` and `after` are -1 for a group that never closes.
#[derive(Debug, Clone)]
pub(super) struct Group {
    pub start: isize,
    pub opener_end: isize,
    pub bars: Vec<isize>,
    pub close: isize,
    pub min: f64,
    pub max: f64,
    pub after: isize,
}

impl Group {
    fn new(start: usize, opener_end: usize) -> Group {
        Group {
            start: start as isize,
            opener_end: opener_end as isize,
            bars: Vec::new(),
            close: -1,
            min: 1.0,
            max: 1.0,
            after: -1,
        }
    }

    /// Where each alternative of the group begins.
    pub fn begins(&self) -> impl Iterator<Item = isize> + '_ {
        std::iter::once(self.opener_end).chain(self.bars.iter().map(|bar| bar + 1))
    }

    /// Where each alternative of the group ends, at its `|` or `)`.
    pub fn ends(&self) -> impl Iterator<Item = isize> + '_ {
        self.bars.iter().copied().chain(std::iter::once(self.close))
    }
}

/// The parts of a pattern, found outside escapes.
#[derive(Debug, Clone, Default)]
pub(super) struct Spans {
    /// The groups whose words a match may do without: one that a repeat allows zero times, one with an empty alternative
    /// at its own level, and a look-around.
    pub skippable: Vec<(usize, usize)>,
    /// The `|` outside every group.
    pub bars: Vec<usize>,
    pub groups: Vec<Group>,
    /// The index in `groups` by the place of the `(`, of a `|`, of the `)`, after the opener, and after the repeat.
    pub open: HashMap<isize, usize>,
    pub bar: HashMap<isize, usize>,
    pub close: HashMap<isize, usize>,
    pub opened: HashMap<isize, usize>,
    pub closed: HashMap<isize, usize>,
    /// The spaces that may be missing, from where each starts to where its repeat ends, and the same from the last unit.
    pub optional: HashMap<isize, isize>,
    pub optional_before: HashMap<isize, isize>,
    /// The number of units inside or on a class up to each place.
    pub class_cover: Vec<usize>,
    /// Whether it holds a look-around, `\b`, `\B`, a back reference or a group with the flag `m`: then a match depends on
    /// the text around a place.
    pub contextual: bool,
    top_bars: HashSet<isize>,
}

impl Spans {
    pub fn is_top_bar(&self, at: isize) -> bool {
        self.top_bars.contains(&at)
    }

    pub fn group(&self, places: &HashMap<isize, usize>, at: isize) -> Option<&Group> {
        places.get(&at).and_then(|index| self.groups.get(*index))
    }

    pub fn of(source: &[u16]) -> Spans {
        struct Open {
            index: usize,
            start: usize,
            branch: usize,
            empty: bool,
        }
        let mut spans = Spans::default();
        let mut open: Vec<Open> = Vec::new();
        let mut classes: Vec<(usize, usize)> = Vec::new();
        let mut i = 0;
        while i < source.len() {
            match ascii(source, i) {
                '\\' => {
                    spans.contextual |= context_escape(source, i);
                    // The rest of a longer escape holds only letters, digits and braces, which open and close nothing.
                    i += 2;
                }
                '{' if counted(source, i) > 0 => i += counted(source, i),
                '[' => {
                    let end = class_end(source, i);
                    classes.push((i, end));
                    i = end + 1;
                }
                '(' => {
                    let end = i + group_opener(source, i, true);
                    spans.contextual |= multiline_opener(source, i);
                    let index = spans.groups.len();
                    spans.groups.push(Group::new(i, end));
                    spans.open.insert(i as isize, index);
                    spans.opened.insert(end as isize, index);
                    open.push(Open {
                        index,
                        start: i,
                        branch: end,
                        empty: false,
                    });
                    i = end;
                }
                '|' => {
                    match open.last_mut() {
                        None => {
                            spans.bars.push(i);
                            spans.top_bars.insert(i as isize);
                        }
                        Some(group) => {
                            group.empty |= i == group.branch;
                            group.branch = i + 1;
                            if let Some(made) = spans.groups.get_mut(group.index) {
                                made.bars.push(i as isize);
                            }
                            spans.bar.insert(i as isize, group.index);
                        }
                    }
                    i += 1;
                }
                ')' if !open.is_empty() => {
                    let Some(group) = open.pop() else { break };
                    let empty = group.empty || i == group.branch;
                    let look = LOOKAROUNDS.iter().any(|opener| holds(source, group.start, opener));
                    spans.contextual |= look;
                    if empty || look || zero_times(source, i + 1) > 0 {
                        spans.skippable.push((group.start, i));
                    }
                    let repeat = repeat_at(source, i + 1);
                    let after = i + 1 + lazy_repeat_at(source, i + 1);
                    if let Some(made) = spans.groups.get_mut(group.index) {
                        made.close = i as isize;
                        (made.min, made.max) = repeat_counts(source, i + 1, repeat);
                        made.after = after as isize;
                    }
                    spans.close.insert(i as isize, group.index);
                    spans.closed.insert(after as isize, group.index);
                    i += 1;
                }
                ' ' if zero_times(source, i + 1) > 0 => {
                    let mut end = i + 1 + zero_times(source, i + 1);
                    end += usize::from(is(source, end, '?'));
                    spans.optional.insert(i as isize, end as isize);
                    spans.optional_before.insert(end as isize - 1, i as isize);
                    i = end;
                }
                _ => i += 1,
            }
        }
        spans.class_cover = class_cover(source.len(), &classes);
        spans
    }
}

fn class_cover(length: usize, classes: &[(usize, usize)]) -> Vec<usize> {
    let mut covered = vec![false; length + 1];
    for (start, close) in classes {
        for place in covered.iter_mut().take(close + 1).skip(*start) {
            *place = true;
        }
    }
    let mut count = 0;
    covered
        .into_iter()
        .map(|inside| {
            count += usize::from(inside);
            count
        })
        .collect()
}
