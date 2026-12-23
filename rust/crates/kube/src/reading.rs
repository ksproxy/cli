//! How cluster.js reads the pattern of a `regex(...)` rule by its text: its places, the sample commands of a reading,
//! and the runs of plain characters in a piece.

use ksp_base::allowlist::{group_places, named_in_pattern};
use ksp_base::js;

/// The most readings of one alternative.
const MAX_READINGS: usize = 256;
/// The most sample commands of one reading that the gate tries.
pub(crate) const MAX_SAMPLES: usize = 16;
/// A sample longer than this is not made: a pattern of counts inside counts would take all the memory.
const MAX_SAMPLE_UNITS: usize = 1 << 20;

/// Splits a pattern at each `sep` that stands outside a group, a class and an escape.
pub(crate) fn split_top(source: &str, sep: char) -> Vec<String> {
    let chars: Vec<char> = source.chars().collect();
    let mut parts = Vec::new();
    let (mut depth, mut start, mut i) = (0i64, 0, 0);
    while i < chars.len() {
        match chars.get(i) {
            Some('\\') => i += 1,
            Some('[') => {
                i += 1;
                while i < chars.len() && chars.get(i) != Some(&']') {
                    i += if chars.get(i) == Some(&'\\') { 2 } else { 1 };
                }
            }
            Some('(') => depth += 1,
            Some(')') => depth -= 1,
            Some(&c) if c == sep && depth == 0 => {
                parts.push(sub(&chars, start, i));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(sub(&chars, start, chars.len()));
    parts
}

/// `source.slice(start, end)`, both clamped.
fn sub(chars: &[char], start: usize, end: usize) -> String {
    let end = end.min(chars.len());
    chars.get(start.min(end)..end).unwrap_or_default().iter().collect()
}

/// The end of the group that opens at index `i`: the index after its ")", passing escapes and classes.
fn group_end(chars: &[char], i: usize) -> usize {
    let mut depth = 0i64;
    let mut j = i;
    while j < chars.len() {
        match chars.get(j) {
            Some('\\') => j += 1,
            Some('[') => {
                j += 1;
                while j < chars.len() && chars.get(j) != Some(&']') {
                    j += if chars.get(j) == Some(&'\\') { 2 } else { 1 };
                }
            }
            Some('(') => depth += 1,
            Some(')') => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    j + 1
}

/// The length of the quantifier at the start, `(?:[*+?]|\{\d*(?:,\d*)?\})\??`, or 0.
fn quantifier_len(chars: &[char]) -> usize {
    let digits = |from: usize| chars.iter().skip(from).take_while(|c| c.is_ascii_digit()).count();
    let body = match chars.first() {
        Some('*' | '+' | '?') => 1,
        Some('{') => {
            let mut at = 1 + digits(1);
            if chars.get(at) == Some(&',') {
                at += 1 + digits(at + 1);
            }
            if chars.get(at) != Some(&'}') {
                return 0;
            }
            at + 1
        }
        _ => return 0,
    };
    body + usize::from(chars.get(body) == Some(&'?'))
}

/// Whether a quantifier allows zero times, as the naming reads it: `?`, `*`, `{0}`, `{00,}`, `{0,n}`.
fn zero_times(quantifier: &[char]) -> bool {
    match quantifier.first() {
        Some('?' | '*') => true,
        Some('{') => {
            let zeros = quantifier.iter().skip(1).take_while(|c| **c == '0').count();
            let after = quantifier.get(1 + zeros);
            zeros > 0 && matches!(after, Some('}' | ','))
        }
        _ => false,
    }
}

fn name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c == '$'
}

fn word_or_dollar(c: char) -> bool {
    js::is_word(c) || c == '$'
}

/// The length of `\?(?:<name>|[a-z]*(?:-[a-z]*)?:)` at the start: what follows the "(" of a group whose words count as
/// the words of the group.
fn group_prefix_len(chars: &[char]) -> usize {
    if chars.first() != Some(&'?') {
        return 0;
    }
    if chars.get(1) == Some(&'<') {
        let start = chars.get(2).is_some_and(|c| name_start(*c));
        let more = chars.iter().skip(3).take_while(|c| word_or_dollar(**c)).count();
        return if start && chars.get(3 + more) == Some(&'>') {
            4 + more
        } else {
            0
        };
    }
    let letters = |from: usize| chars.iter().skip(from).take_while(|c| c.is_ascii_lowercase()).count();
    let mut at = 1 + letters(1);
    if chars.get(at) == Some(&'-') {
        at += 1 + letters(at + 1);
    }
    if chars.get(at) == Some(&':') { at + 1 } else { 0 }
}

/// The text without the group prefix at its start.
pub(crate) fn group_prefix(piece: &str) -> String {
    let chars: Vec<char> = piece.chars().collect();
    chars
        .get(group_prefix_len(&chars)..)
        .unwrap_or_default()
        .iter()
        .collect()
}

/// A piece of a pattern that is plain text: letters, digits, `-_/,=:@`, and a "\" before a character that is not a
/// letter or a digit.
fn plain_piece(text: &str) -> bool {
    let mut chars = text.chars();
    let mut any = false;
    while let Some(c) = chars.next() {
        any = true;
        let ok = match c {
            '\\' => chars
                .next()
                .is_some_and(|n| !n.is_ascii_alphanumeric() && n.len_utf16() == 1),
            c => c.is_ascii_alphanumeric() || "-_/,=:@".contains(c),
        };
        if !ok {
            return false;
        }
    }
    any
}

/// The words of a plain piece, without its escapes.
fn unescaped(piece: &str) -> String {
    let mut out = String::new();
    let mut chars = piece.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(n @ ('\n' | '\r' | '\u{2028}' | '\u{2029}')) => out.extend(['\\', n]),
                Some(n) => out.push(n),
                None => out.push('\\'),
            },
            c => out.push(c),
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sep {
    /// One plain space.
    Space,
    /// A space with a quantifier that keeps at least one.
    Loose,
    /// A space that may be missing or a `\s`, after which the naming does not count the word before as alone.
    Weak,
}

pub(crate) enum Item {
    Sep(Sep),
    /// A group that may match nothing, which the naming looks past.
    Optional,
    /// A piece between them; `words` are what it stands for when it is plain.
    Text {
        text: String,
        words: Option<Vec<String>>,
    },
}

/// One alternative of a pattern as a list of items, without a "^" at its start and a "$" at its end.
pub(crate) fn alternative_items(alternative: &str) -> Vec<Item> {
    let source = alternative.strip_prefix('^').unwrap_or(alternative);
    let source = source.strip_suffix('$').unwrap_or(source);
    let chars: Vec<char> = source.chars().collect();
    let rest = |from: usize| chars.get(from..).unwrap_or_default();
    let mut items = Vec::new();
    let mut text = String::new();
    let mut group: Option<Vec<String>> = None;
    let flush = |items: &mut Vec<Item>, text: &mut String, group: &mut Option<Vec<String>>| {
        if !text.is_empty() {
            let words = group
                .take()
                .or_else(|| plain_piece(text).then(|| vec![unescaped(text)]));
            items.push(Item::Text {
                text: std::mem::take(text),
                words,
            });
        }
        text.clear();
        *group = None;
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars.get(i).copied().unwrap_or_default();
        let escaped_space = c == '\\' && chars.get(i + 1) == Some(&'s');
        if c == ' ' || escaped_space {
            let width = if c == ' ' { 1 } else { 2 };
            let count = quantifier_len(rest(i + width));
            flush(&mut items, &mut text, &mut group);
            let quantifier = rest(i + width).get(..count).unwrap_or_default();
            let sep = if width == 1 && count == 0 {
                Sep::Space
            } else if width == 2 || zero_times(quantifier) {
                Sep::Weak
            } else {
                Sep::Loose
            };
            items.push(Item::Sep(sep));
            i += width + count;
        } else if c == '(' {
            let end = group_end(&chars, i);
            let count = quantifier_len(rest(end));
            let quantifier = rest(end).get(..count).unwrap_or_default();
            if zero_times(quantifier) {
                flush(&mut items, &mut text, &mut group);
                items.push(Item::Optional);
            } else {
                let inner: Vec<char> = chars
                    .get(i + 1..end.saturating_sub(1).min(chars.len()).max(i + 1))
                    .unwrap_or_default()
                    .to_vec();
                let inner = inner.get(group_prefix_len(&inner)..).unwrap_or_default();
                let alternatives = split_top(&inner.iter().collect::<String>(), '|');
                let plain = count == 0 && text.is_empty() && alternatives.iter().all(|word| plain_piece(word));
                text.push_str(&sub(&chars, i, end + count));
                group = plain.then(|| alternatives.iter().map(|word| unescaped(word)).collect());
            }
            i = end + count;
        } else {
            let width = if c == '\\' { 2 } else { 1 };
            if c == '[' {
                // As the JavaScript: the end of a group around the rest, so a class takes the rest of the alternative.
                let mut wrapped = vec!['('];
                wrapped.extend_from_slice(rest(i));
                wrapped.push(')');
                let close = group_end(&wrapped, 0).saturating_sub(2);
                text.push_str(&sub(&chars, i, i + close));
                i += close;
            } else {
                text.push_str(&sub(&chars, i, i + width));
                i += width;
            }
            group = None;
        }
    }
    flush(&mut items, &mut text, &mut group);
    items
}

/// The pieces of an alternative that are read as places, each word kept only when the naming can name it in this
/// alternative and in the whole pattern.
fn leading_places(alternative: &str, source: &str) -> Vec<Vec<String>> {
    #[derive(PartialEq)]
    enum Last {
        Start,
        Optional,
        None,
        Sep(Sep),
    }
    let named = |word: &String| {
        [alternative, source]
            .iter()
            .all(|pattern| named_in_pattern(word, pattern) == Some(true))
    };
    let mut places: Vec<Vec<String>> = Vec::new();
    let (mut sep, mut placed) = (Last::Start, false);
    for item in alternative_items(alternative) {
        match item {
            Item::Optional => {
                if sep == Last::Start {
                    sep = Last::Optional;
                }
            }
            Item::Sep(found) => {
                if found == Sep::Weak && placed {
                    places.pop();
                }
                if sep == Last::Start
                    || sep == Last::Sep(Sep::Loose)
                    || sep == Last::Optional
                    || found == Sep::Weak
                    || (found == Sep::Space && sep == Last::Sep(Sep::Space))
                {
                    break;
                }
                sep = Last::Sep(found);
                placed = false;
            }
            Item::Text { words, .. } => {
                if !matches!(sep, Last::Start | Last::Optional | Last::Sep(Sep::Space)) {
                    break;
                }
                let words: Vec<String> = words
                    .unwrap_or_default()
                    .into_iter()
                    .filter(&named)
                    .map(|word| if word == "*" { "\\*".to_owned() } else { word })
                    .collect();
                if words.is_empty() {
                    break;
                }
                places.push(words);
                sep = Last::None;
                placed = true;
            }
        }
    }
    places
}

/// A pattern with a lookaround, `\b`, `\B`, a backreference or a group with the flag m has no reading:
/// `\(\?<?[=!]|\\[bB1-9]|\\k<|\(\?[a-z]*m[a-z]*(?:-[a-z]*)?:`.
pub(crate) fn no_reading(source: &str) -> bool {
    let chars: Vec<char> = source.chars().collect();
    let at = |i: usize| chars.get(i).copied().unwrap_or('\0');
    (0..chars.len()).any(|i| match at(i) {
        '\\' => matches!(at(i + 1), 'b' | 'B' | '1'..='9') || (at(i + 1) == 'k' && at(i + 2) == '<'),
        '(' if at(i + 1) == '?' => {
            let look = if at(i + 2) == '<' { i + 3 } else { i + 2 };
            if matches!(at(look), '=' | '!') {
                return true;
            }
            let mut end = i + 2;
            while at(end).is_ascii_lowercase() {
                end += 1;
            }
            let flags = chars.get(i + 2..end).unwrap_or_default();
            if !flags.contains(&'m') {
                return false;
            }
            if at(end) == '-' {
                end += 1;
                while at(end).is_ascii_lowercase() {
                    end += 1;
                }
            }
            at(end) == ':'
        }
        _ => false,
    })
}

/// One reading of a rule: tokens as a word rule writes them, with its alternative (None for a word rule).
pub(crate) struct Reading {
    pub tokens: Vec<String>,
    pub alternative: Option<String>,
}

/// The readings of the pattern of a regex rule: every way to read the leading places of each alternative.
pub(crate) fn pattern_readings(source: &str) -> Vec<Reading> {
    if no_reading(source) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for alternative in split_top(source, '|') {
        let mut readings: Vec<Vec<String>> = vec![Vec::new()];
        for words in leading_places(&alternative, source) {
            if readings.len() * words.len() > MAX_READINGS {
                break;
            }
            readings = readings
                .iter()
                .flat_map(|reading| {
                    words.iter().map(move |word| {
                        let mut next = reading.clone();
                        next.push(word.clone());
                        next
                    })
                })
                .collect();
        }
        out.extend(
            readings
                .into_iter()
                .filter(|tokens| !tokens.is_empty())
                .map(|tokens| Reading {
                    tokens,
                    alternative: Some(alternative.clone()),
                }),
        );
    }
    out
}

/// The characters that a class or a wildcard of a sample stands for, in this order: letters first.
fn sample_chars() -> Vec<u16> {
    let mut chars: Vec<u16> = "xqzabcdefghijklmnoprstuvwy0123456789".encode_utf16().collect();
    for c in 32..127u16 {
        if !chars.contains(&c) {
            chars.push(c);
        }
    }
    chars
}

/// The mark of a character or a part of a sample that the pattern does not write.
const OPEN_MARK: u16 = 1;

/// The least and the most times of a count after a part (`""` is once), or None for one that the pattern reads as text
/// or of more than 1000 times. A most of `usize::MAX` is no limit.
fn count_range(count: &[u16]) -> Option<(usize, usize)> {
    let mut plain = String::from_utf16_lossy(count);
    if plain.len() > 1 && plain.ends_with('?') {
        plain.pop();
    }
    match plain.as_str() {
        "" => return Some((1, 1)),
        "?" => return Some((0, 1)),
        "*" => return Some((0, usize::MAX)),
        "+" => return Some((1, usize::MAX)),
        _ => {}
    }
    let inside = plain.strip_prefix('{')?.strip_suffix('}')?;
    let (least, rest) = match inside.split_once(',') {
        Some((least, rest)) => (least, Some(rest)),
        None => (inside, None),
    };
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if !digits(least) || rest.is_some_and(|rest| !rest.is_empty() && !digits(rest)) {
        return None;
    }
    let number = |text: &str| text.parse::<usize>().unwrap_or(usize::MAX);
    let least = number(least);
    if least > 1000 {
        return None;
    }
    Some(match rest {
        None => (least, least),
        Some("") => (least, usize::MAX),
        Some(most) => (least, number(most)),
    })
}

/// Why a pattern gives no samples.
pub(crate) enum NoSamples {
    /// A part that is not written, or more than `MAX_SAMPLES` texts: the path stays open for it.
    Unknown,
    /// A sample that cannot be made: too long, or with half of a surrogate pair. No command of it can be tried, so the
    /// path stays closed.
    Unmade,
}

struct Sampler<'a> {
    source: &'a [u16],
    i: usize,
    chars: Vec<u16>,
}

type Texts = Vec<Vec<u16>>;

fn ascii(c: char) -> u16 {
    u16::from(u8::try_from(c).unwrap_or(0))
}

impl Sampler<'_> {
    fn at(&self, i: usize) -> Option<u16> {
        self.source.get(i).copied()
    }

    fn is(&self, i: usize, c: char) -> bool {
        self.at(i) == Some(ascii(c))
    }

    /// The text of one character that the class or escape of `pattern` takes.
    fn one(&self, test: impl Fn(u16) -> bool) -> Result<Texts, NoSamples> {
        let mut taken = self.chars.iter().copied().filter(|c| test(*c));
        let first = taken.next().ok_or(NoSamples::Unknown)?;
        let only = taken.next().is_none() && !test(ascii('\t')) && !test(0xe9);
        Ok(vec![if only { vec![first] } else { vec![OPEN_MARK, first] }])
    }

    fn one_of(&self, pattern: &[u16]) -> Result<Texts, NoSamples> {
        let pattern = String::from_utf16_lossy(pattern);
        self.one(|c| group_places(&pattern, &String::from_utf16_lossy(&[c])).is_some())
    }

    /// The length of `\((?:\?(?:<name>|[a-z]*(?:-[a-z]*)?:))?` at the position.
    fn prefix_len(&self) -> usize {
        let rest: Vec<char> = self
            .source
            .iter()
            .skip(self.i + 1)
            .map(|u| char::from_u32(u32::from(*u)).unwrap_or('\u{fffd}'))
            .collect();
        1 + group_prefix_len(&rest)
    }

    fn atom(&mut self) -> Result<Texts, NoSamples> {
        let c = self.at(self.i).ok_or(NoSamples::Unknown)?;
        if c == ascii('(') {
            self.i += self.prefix_len();
            let texts = self.alternatives()?;
            self.i += 1;
            return Ok(texts);
        }
        if c == ascii('[') {
            let mut end = self.i + 1;
            while !self.is(end, ']') {
                if end >= self.source.len() {
                    return Err(NoSamples::Unknown);
                }
                end += if self.is(end, '\\') { 2 } else { 1 };
            }
            let class = self.source.get(self.i..=end).ok_or(NoSamples::Unknown)?.to_vec();
            self.i = end + 1;
            return self.one_of(&class);
        }
        self.i += 1;
        if c == ascii('.') {
            return self.one(|c| c != ascii('\n'));
        }
        if c == ascii('^') || c == ascii('$') {
            return Ok(vec![Vec::new()]);
        }
        if c != ascii('\\') {
            return Ok(vec![vec![c]]);
        }
        let hex = |from: usize, n: usize| {
            (from..from + n).all(|i| {
                self.at(i)
                    .is_some_and(|u| u < 128 && u8::try_from(u).is_ok_and(|b| b.is_ascii_hexdigit()))
            })
        };
        let next = self.at(self.i).ok_or(NoSamples::Unknown)?;
        let length = if next == ascii('x') && hex(self.i + 1, 2) {
            3
        } else if next == ascii('u') && hex(self.i + 1, 4) {
            5
        } else if "sSwWdD".encode_utf16().any(|u| u == next)
            || !(next < 128 && u8::try_from(next).is_ok_and(|b| b.is_ascii_alphanumeric()))
        {
            1
        } else {
            return Err(NoSamples::Unknown);
        };
        let mut escape = vec![ascii('\\')];
        escape.extend_from_slice(self.source.get(self.i..self.i + length).ok_or(NoSamples::Unknown)?);
        self.i += length;
        self.one_of(&escape)
    }

    fn sequence(&mut self) -> Result<Texts, NoSamples> {
        let mut texts: Texts = vec![Vec::new()];
        while self.i < self.source.len() && !self.is(self.i, '|') && !self.is(self.i, ')') {
            let part = self.atom()?;
            let space = part.len() == 1 && part.first().is_some_and(|p| p.as_slice() == [ascii(' ')]);
            let rest: Vec<char> = self
                .source
                .iter()
                .skip(self.i)
                .map(|u| char::from_u32(u32::from(*u)).unwrap_or('\u{fffd}'))
                .collect();
            let length = quantifier_len(&rest);
            let count = self.source.get(self.i..self.i + length).unwrap_or_default();
            let (least, most) = count_range(count).ok_or(NoSamples::Unknown)?;
            self.i += length;
            // A command has one space between its words: a space with a count stands for one space, or none.
            let last = if space { least.max(1).min(most) } else { most };
            let both = last.saturating_sub(least) <= 1;
            let mut counts = vec![least];
            if both && last != least {
                counts.push(last);
            }
            let mut repeated = Vec::new();
            for n in counts {
                let mut made: Texts = vec![Vec::new()];
                for _ in 0..n {
                    let mut longer = Vec::new();
                    'all: for text in &made {
                        for p in &part {
                            if text.len() + p.len() > MAX_SAMPLE_UNITS {
                                return Err(NoSamples::Unmade);
                            }
                            longer.push([text.as_slice(), p].concat());
                            if longer.len() > MAX_SAMPLES {
                                break 'all;
                            }
                        }
                    }
                    made = longer;
                }
                if last > least && !both {
                    made = made
                        .iter()
                        .map(|text| [&[OPEN_MARK], text.as_slice()].concat())
                        .collect();
                }
                repeated.extend(made);
            }
            let mut joined = Vec::new();
            for text in &texts {
                for p in &repeated {
                    if text.len() + p.len() > MAX_SAMPLE_UNITS {
                        return Err(NoSamples::Unmade);
                    }
                    joined.push([text.as_slice(), p].concat());
                }
            }
            texts = joined;
            if texts.len() > MAX_SAMPLES {
                return Err(NoSamples::Unknown);
            }
        }
        Ok(texts)
    }

    fn alternatives(&mut self) -> Result<Texts, NoSamples> {
        let mut texts = Texts::new();
        loop {
            texts.extend(self.sequence()?);
            if texts.len() > MAX_SAMPLES {
                return Err(NoSamples::Unknown);
            }
            if !self.is(self.i, '|') {
                return Ok(texts);
            }
            self.i += 1;
        }
    }
}

/// A sample command: its words, the indexes of the words that a part of the rule does not write, and the places where
/// the rule lets more words stand.
pub(crate) struct Sample {
    pub args: Vec<String>,
    pub open: Vec<usize>,
    pub ends: Vec<usize>,
}

/// The samples of one alternative: its texts with every count at its least, one for each way through its groups, split
/// at spaces.
pub(crate) fn pattern_samples(alternative: &str) -> Result<Vec<Sample>, NoSamples> {
    let source: Vec<u16> = alternative.encode_utf16().collect();
    // Deeper than a rule may be (250 groups): a pattern nested this deep would end the stack.
    if source.iter().filter(|u| **u == ascii('(')).count() > 300 {
        return Err(NoSamples::Unmade);
    }
    let mut sampler = Sampler {
        source: &source,
        i: 0,
        chars: sample_chars(),
    };
    let texts = sampler.alternatives()?;
    let mut samples = Vec::new();
    for text in &texts {
        let mut sample = Sample {
            args: Vec::new(),
            open: Vec::new(),
            ends: Vec::new(),
        };
        for word in text.split(|u| *u == ascii(' ')) {
            let plain: Vec<u16> = word.iter().copied().filter(|u| *u != OPEN_MARK).collect();
            if plain.is_empty() && !word.is_empty() {
                sample.ends.push(sample.args.len());
                continue;
            }
            if word.len() != plain.len() {
                sample.open.push(sample.args.len());
            }
            sample
                .args
                .push(String::from_utf16(&plain).map_err(|_| NoSamples::Unmade)?);
        }
        samples.push(sample);
    }
    Ok(samples)
}

/// The mark of a part of a piece that is not plain text.
const OPEN_PART: char = '\0';

/// A piece of a pattern as the text it matches, with `OPEN_PART` for each part that is not plain text.
fn piece_text(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let at = |i: usize| chars.get(i).copied();
    let hex = |from: usize, n: usize| -> Option<char> {
        let digits: String = chars.get(from..from + n)?.iter().collect();
        if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let code = u32::from_str_radix(&digits, 16).ok()?;
        Some(char::from_u32(code).unwrap_or('\u{fffd}'))
    };
    let line_end = |c: char| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}');
    let mut out = String::new();
    let mut i = 0;
    while let Some(c) = at(i) {
        // The end of a class that starts here, when it is closed.
        let class = || {
            let mut j = i + 1;
            while let Some(c) = at(j) {
                match c {
                    ']' => return Some(j + 1),
                    '\\' if at(j + 1).is_some_and(|n| !line_end(n)) => j += 2,
                    '\\' => return None,
                    _ => j += 1,
                }
            }
            None
        };
        if c == '['
            && let Some(end) = class()
        {
            out.push(OPEN_PART);
            i = end;
        } else if c == '(' {
            let mut length = 1;
            if at(i + 1) == Some('?') {
                let look = if at(i + 2) == Some('<') { 3 } else { 2 };
                if matches!(at(i + look), Some('=' | '!')) {
                    length = look + 1;
                } else {
                    length += group_prefix_len(chars.get(i + 1..).unwrap_or_default());
                }
            }
            out.push(OPEN_PART);
            i += length;
        } else if c == '\\'
            && let Some(n) = at(i + 1)
        {
            // Also a line end, which is no letter or digit and so is the character itself.
            if n == 'x'
                && let Some(found) = hex(i + 2, 2)
            {
                out.push(found);
                i += 4;
            } else if n == 'u'
                && let Some(found) = hex(i + 2, 4)
            {
                out.push(found);
                i += 6;
            } else if n == 'c' && at(i + 2).is_some_and(|l| l.is_ascii_alphabetic()) {
                out.push(OPEN_PART);
                i += 3;
            } else {
                out.push(if n.is_ascii_alphanumeric() { OPEN_PART } else { n });
                i += 2;
            }
        } else {
            out.push(if ".)|*+?{}^$".contains(c) { OPEN_PART } else { c });
            i += 1;
        }
    }
    out
}

/// The words that a piece holds standing apart: the runs of letters, digits and "-" with an open part, a white space,
/// or an end of the piece on each side; where kubectl reads a resource, a "," before and ",./" after set them apart too.
pub(crate) fn piece_runs(text: &str, resource: bool) -> Vec<String> {
    let plain: Vec<char> = piece_text(text).chars().collect();
    let in_run = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let apart = |c: Option<&char>, separators: &str| {
        c.is_none_or(|c| *c == OPEN_PART || js::is_space(*c) || (resource && separators.contains(*c)))
    };
    let mut runs = Vec::new();
    let mut i = 0;
    while i < plain.len() {
        if !plain.get(i).is_some_and(|c| in_run(*c)) {
            i += 1;
            continue;
        }
        let mut end = i;
        while plain.get(end).is_some_and(|c| in_run(*c)) {
            end += 1;
        }
        let before = i.checked_sub(1).and_then(|j| plain.get(j));
        if apart(before, ",") && apart(plain.get(end), ",./") {
            runs.push(plain.get(i..end).unwrap_or_default().iter().collect());
        }
        i = end;
    }
    runs
}

/// An alternative with each space written another way (`\x20`, `\u0020`, `[ ]` or `\ `) made `\s`.
pub(crate) fn spaces_as_separators(alternative: &str) -> String {
    let chars: Vec<char> = alternative.chars().collect();
    let line_end = |c: &char| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}');
    let starts = |i: usize, what: &str| what.chars().enumerate().all(|(k, c)| chars.get(i + k) == Some(&c));
    let mut out = String::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let mut end = i + 1;
        if c == '[' {
            let mut j = i + 1;
            loop {
                match chars.get(j) {
                    Some(']') => {
                        end = j + 1;
                        break;
                    }
                    Some('\\') if chars.get(j + 1).is_some_and(|n| !line_end(n)) => j += 2,
                    Some('\\') | None => break,
                    Some(_) => j += 1,
                }
            }
        } else if c == '\\' && chars.get(i + 1).is_some_and(|n| !line_end(n)) {
            end = if starts(i + 1, "x20") {
                i + 4
            } else if starts(i + 1, "u0020") {
                i + 6
            } else {
                i + 2
            };
        }
        let part = sub(&chars, i, end);
        match part.as_str() {
            "[ ]" | "\\x20" | "\\u0020" | "\\ " => out.push_str("\\s"),
            _ => out.push_str(&part),
        }
        i = end;
    }
    out
}

/// The limits of the sampler, which no rule of a sensible length reaches.
#[cfg(test)]
mod tests {
    use super::*;

    fn samples(pattern: &str) -> Result<Vec<Vec<String>>, &'static str> {
        match pattern_samples(pattern) {
            Ok(samples) => Ok(samples.into_iter().map(|sample| sample.args).collect()),
            Err(NoSamples::Unknown) => Err("unknown"),
            Err(NoSamples::Unmade) => Err("unmade"),
        }
    }

    #[test]
    fn a_part_that_is_not_written_or_too_many_texts_leave_the_path_open() {
        assert_eq!(samples("get [ab"), Err("unknown"));
        assert_eq!(samples("get \\u0073a"), Ok(vec![vec!["get".into(), "sa".into()]]));
        assert_eq!(
            samples("get [a-z]{2} [a-z]{3}").map(|s| s.len() <= MAX_SAMPLES),
            Ok(true)
        );
        assert_eq!(samples("get \\x73a"), Ok(vec![vec!["get".into(), "sa".into()]]));
        // More than the texts that are tried, out of a count of a part with several.
        assert_eq!(samples("get (a|b|c|d|e){2}"), Err("unknown"));
        assert_eq!(samples("get (a|b|c|d|e|f|g|h|i|j|k|l|m|n|o|p|q)"), Err("unknown"));
    }

    #[test]
    fn a_sample_that_is_too_long_or_nested_too_deep_is_not_made() {
        // One part repeated over the limit, and two parts that are over it together.
        assert_eq!(samples("get ((x{1000}){1000}){2}"), Err("unmade"));
        assert_eq!(samples("get (x{1000}){1000}(y{1000}){100}"), Err("unmade"));
        let deep = format!("{}a{}", "(".repeat(301), ")".repeat(301));
        assert_eq!(samples(&deep), Err("unmade"));
    }

    #[test]
    fn a_look_ahead_is_an_open_part_of_a_piece() {
        assert_eq!(piece_runs("(?=x)secrets", false), ["x", "secrets"]);
    }
}
