//! The warnings of http-block.js for a `regex(...)` block rule that surely never matches, or never matches where it writes
//! something. The pattern is read as far as these warnings need; it compiled already, so nothing is checked.

use ksp_base::http::request::RequestOptions;

/// No rule of an inventory nests deeper (the engine refuses it); a session file that was edited must not end the program.
const MAX_GROUPS: usize = 250;

#[derive(Debug, Clone, Copy, PartialEq)]
enum GroupType {
    Plain,
    Look,
    Flags { on_i: bool, off_i: bool },
}

enum Kind {
    Literal(char),
    Group(GroupType, Vec<Vec<Item>>),
    /// ^ or $.
    Anchor,
    /// A class, an escape of a class, a dot, a back reference.
    Other,
}

struct Item {
    kind: Kind,
    /// The least number of times the quantifier lets it match.
    min: u64,
    /// Repeated by a plain "+".
    plus: bool,
    /// The item with its quantifier as the pattern writes it.
    text: String,
}

struct Parser<'a> {
    source: &'a [char],
    at: usize,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.source.get(self.at + ahead).copied()
    }

    fn digits(&self, ahead: usize) -> (usize, u64) {
        let mut n = 0;
        let mut value: u64 = 0;
        while let Some(digit) = self.peek(ahead + n).and_then(|c| c.to_digit(10)) {
            value = value.saturating_mul(10).saturating_add(u64::from(digit));
            n += 1;
        }
        (n, value)
    }

    /// /^\{(\d+)(?:,\d*)?\}/: the length and the lower bound.
    fn braces(&self) -> Option<(usize, u64)> {
        if self.peek(0) != Some('{') {
            return None;
        }
        let (n, min) = self.digits(1);
        if n == 0 {
            return None;
        }
        let mut len = 1 + n;
        if self.peek(len) == Some(',') {
            len += 1;
            len += self.digits(len).0;
        }
        (self.peek(len) == Some('}')).then_some((len + 1, min))
    }

    fn quantifier(&mut self) -> u64 {
        let ch = self.peek(0);
        let braces = self.braces();
        let min = match (ch, braces) {
            (Some('*' | '?'), _) => 0,
            (_, Some((_, min))) => min,
            (Some('+'), None) => 1,
            _ => return 1,
        };
        self.at += braces.map_or(1, |(len, _)| len);
        if self.peek(0) == Some('?') {
            self.at += 1;
        }
        min
    }

    /// The opener of a group after "(": /^\?(?:(:)|(=|!|<=|<!)|<[^>]*>|([a-z]*)(?:-([a-z]*))?:)/, as its length and type.
    fn opener(&self) -> (usize, GroupType) {
        let plain = (0, GroupType::Plain);
        if self.peek(0) != Some('?') {
            return plain;
        }
        match self.peek(1) {
            Some(':') => return (2, GroupType::Plain),
            Some('=' | '!') => return (2, GroupType::Look),
            Some('<') if matches!(self.peek(2), Some('=' | '!')) => return (3, GroupType::Look),
            Some('<') => {
                let rest = self.source.get(self.at + 2..).unwrap_or_default();
                return rest
                    .iter()
                    .position(|c| *c == '>')
                    .map_or(plain, |end| (end + 3, GroupType::Plain));
            }
            _ => {}
        }
        let mut len = 1;
        let mut letters = || {
            let start = len;
            while self.peek(len).is_some_and(|c| c.is_ascii_lowercase()) {
                len += 1;
            }
            let found = self.source.get(self.at + start..self.at + len);
            found.is_some_and(|letters| letters.contains(&'i'))
        };
        let on_i = letters();
        let mut off_i = false;
        if self.peek(len) == Some('-') {
            len += 1;
            let start = len;
            while self.peek(len).is_some_and(|c| c.is_ascii_lowercase()) {
                len += 1;
            }
            let found = self.source.get(self.at + start..self.at + len);
            off_i = found.is_some_and(|letters| letters.contains(&'i'));
        }
        if self.peek(len) == Some(':') {
            (len + 1, GroupType::Flags { on_i, off_i })
        } else {
            plain
        }
    }

    fn group(&mut self) -> Kind {
        self.at += 1;
        let (len, group) = self.opener();
        self.at += len;
        if self.depth >= MAX_GROUPS {
            self.at = self.source.len();
            return Kind::Other;
        }
        self.depth += 1;
        let alternatives = self.alternatives();
        self.depth -= 1;
        self.at += 1;
        Kind::Group(group, alternatives)
    }

    fn class(&mut self) -> Kind {
        self.at += if self.peek(1) == Some('^') { 2 } else { 1 };
        while self.peek(0).is_some_and(|c| c != ']') {
            self.at += if self.peek(0) == Some('\\') { 2 } else { 1 };
        }
        self.at += 1;
        Kind::Other
    }

    /// An escape that stands for a character or a class: \xHH, \uHHHH, \cX, \k<name>, else two.
    fn escape(&mut self) -> Kind {
        let hex = |n: usize| (2..2 + n).all(|k| self.peek(k).is_some_and(|c| c.is_ascii_hexdigit()));
        let long = match self.peek(1) {
            Some('x') if hex(2) => Some(4),
            Some('u') if hex(4) => Some(6),
            Some('c') if self.peek(2).is_some_and(|c| c.is_ascii_alphabetic()) => Some(3),
            Some('k') if self.peek(2) == Some('<') => {
                let rest = self.source.get(self.at + 3..).unwrap_or_default();
                rest.iter().position(|c| *c == '>').map(|end| end + 4)
            }
            _ => None,
        };
        let escaped = self.peek(1);
        self.at += long.unwrap_or(2);
        match escaped {
            Some(c) if long.is_none() && !c.is_ascii_alphanumeric() => Kind::Literal(c),
            _ => Kind::Other,
        }
    }

    fn single(&mut self, ch: char) -> Kind {
        self.at += 1;
        match ch {
            '^' | '$' => Kind::Anchor,
            '.' => Kind::Other,
            _ => Kind::Literal(ch),
        }
    }

    fn alternatives(&mut self) -> Vec<Vec<Item>> {
        let mut found = vec![Vec::new()];
        while let Some(ch) = self.peek(0).filter(|c| *c != ')') {
            if ch == '|' {
                found.push(Vec::new());
                self.at += 1;
                continue;
            }
            let from = self.at;
            let kind = match ch {
                '(' => self.group(),
                '[' => self.class(),
                '\\' => self.escape(),
                _ => self.single(ch),
            };
            let plus = self.peek(0) == Some('+');
            let min = self.quantifier();
            let end = self.at.min(self.source.len());
            let text = self.source.get(from.min(end)..end).unwrap_or_default().iter().collect();
            if let Some(alternative) = found.last_mut() {
                alternative.push(Item { kind, min, plus, text });
            }
        }
        found
    }
}

fn parse(source: &str) -> Vec<Vec<Item>> {
    let source: Vec<char> = source.chars().collect();
    Parser {
        source: &source,
        at: 0,
        depth: 0,
    }
    .alternatives()
}

/// The character of a literal that must match at least once and passes `test`.
fn literal(item: Option<&Item>, test: impl Fn(char) -> bool) -> Option<char> {
    match item {
        Some(Item {
            kind: Kind::Literal(ch),
            min,
            ..
        }) if *min >= 1 && test(*ch) => Some(*ch),
        _ => None,
    }
}

fn is_char(item: Option<&Item>, wanted: char) -> bool {
    literal(item, |ch| ch == wanted).is_some()
}

/// The characters that a path segment may hold, as a literal of a pattern stands for them.
fn is_segment(item: Option<&Item>) -> bool {
    literal(item, |ch| ch.is_ascii_alphanumeric() || "-._~!$&'()*+,=:%".contains(ch)).is_some()
}

/// A character that may not stand right after the space that follows the method: the second word starts with "/" or is
/// +body.
fn not_second(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'
}

/// The runs of items that every match goes through: the one alternative of the pattern, and inside it, again and again,
/// the one alternative of a plain or flags group that must match at least once. Each run with whether the flag i is on.
fn required_runs<'a>(alternatives: &'a [Vec<Item>], around: bool, runs: &mut Vec<(&'a [Item], bool)>) {
    let [run] = alternatives else {
        return;
    };
    runs.push((run, around));
    for item in run {
        if let Kind::Group(group, inner) = &item.kind
            && *group != GroupType::Look
            && item.min >= 1
        {
            let caseless = match group {
                GroupType::Flags { on_i, off_i } => *on_i || (around && !off_i),
                _ => around,
            };
            required_runs(inner, caseless, runs);
        }
    }
}

/// The first place of a run where `test` holds.
fn first_place<'a>(
    runs: &[(&'a [Item], bool)],
    test: impl Fn(&[Item], usize, bool) -> bool,
) -> Option<(&'a [Item], usize)> {
    runs.iter().find_map(|(items, caseless)| {
        (0..items.len())
            .find(|&k| test(items, k, *caseless))
            .map(|k| (*items, k))
    })
}

fn literals(items: &[Item]) -> String {
    items.iter().filter_map(|item| literal(Some(item), |_| true)).collect()
}

/// The piece of a required run that writes a "/" right after a character of a segment, as written.
fn slash_piece(runs: &[(&[Item], bool)]) -> Option<String> {
    let (items, k) = first_place(runs, |items, k, _| {
        is_segment(items.get(k)) && is_char(items.get(k + 1), '/')
    })?;
    let mut start = k;
    while start > 0 && is_segment(items.get(start - 1)) {
        start -= 1;
    }
    let mut end = k + 1;
    while is_segment(items.get(end + 1)) || (is_char(items.get(end + 1), '/') && is_segment(items.get(end + 2))) {
        end += 1;
    }
    Some(literals(items.get(start..=end)?))
}

/// The piece that a required run writes after a space, when a letter, a digit, "_" or "-" follows it: those characters,
/// whether the space is repeated by a plain "+", and the space and those characters as the pattern writes them.
fn space_before_word(runs: &[(&[Item], bool)]) -> Option<(String, bool, String)> {
    let (items, k) = first_place(runs, |items, k, _| {
        is_char(items.get(k), ' ') && literal(items.get(k + 1), not_second).is_some()
    })?;
    let mut end = k + 1;
    while literal(items.get(end + 1), not_second).is_some() {
        end += 1;
    }
    let written = items.get(k..=end)?.iter().map(|item| item.text.as_str()).collect();
    Some((literals(items.get(k + 1..=end)?), items.get(k)?.plus, written))
}

/// The encoded "/" that a required run writes, without the flag i, as written: %2f, and without the virtual host %2F.
fn encoded_slash(runs: &[(&[Item], bool)], vhost: bool) -> Option<String> {
    let last = |ch: char| ch == 'f' || (!vhost && ch == 'F');
    let (items, k) = first_place(runs, |items, k, caseless| {
        !caseless
            && is_char(items.get(k), '%')
            && is_char(items.get(k + 1), '2')
            && literal(items.get(k + 2), last).is_some()
    })?;
    literal(items.get(k + 2), last).map(|ch| format!("%2{ch}"))
}

/// Whether every alternative surely never matches at the start of the words, which start with the method in capitals and
/// a space, then a word that starts with "/" or is +body.
fn dead_start(alternatives: &[Vec<Item>]) -> bool {
    alternatives.iter().all(|items| {
        let mut k = 0;
        while matches!(items.get(k), Some(Item { kind: Kind::Anchor, .. })) {
            k += 1;
        }
        if let Some(Item {
            kind: Kind::Group(group, inner),
            min,
            ..
        }) = items.get(k)
        {
            return *group == GroupType::Plain && *min >= 1 && dead_start(inner);
        }
        while let Some(ch) = literal(items.get(k), |c| c.is_ascii_alphabetic()) {
            if ch.is_ascii_lowercase() {
                return true;
            }
            k += 1;
        }
        is_char(items.get(k), ' ') && literal(items.get(k + 1), not_second).is_some()
    })
}

/// The warnings of a `regex(...)` block rule, given the pattern inside it.
pub(crate) fn pattern_warnings(source: &str, i: usize, options: RequestOptions) -> Vec<String> {
    let tree = parse(source);
    let mut runs = Vec::new();
    required_runs(&tree, false, &mut runs);
    let mut found = Vec::new();
    let dead = dead_start(&tree);
    if dead {
        found.push(format!(
            "block[{i}]: this pattern never matches: the words of a request are the method in capital letters, then each \
             path segment with its leading \"/\""
        ));
    }
    if let Some(piece) = slash_piece(&runs) {
        let split = piece.split('/').collect::<Vec<_>>().join(" /");
        found.push(format!(
            "block[{i}]: this pattern writes \"{piece}\": a path is matched one segment at a time, each with its \"/\", \
             with a space between them; write \"/{split}\""
        ));
    }
    if first_place(&runs, |items, k, _| {
        is_char(items.get(k), ' ') && is_char(items.get(k + 1), ' ')
    })
    .is_some()
    {
        found.push(format!(
            "block[{i}]: this pattern writes two spaces in a row, which never match: the words of a request are joined by \
             single spaces"
        ));
    }
    match (!dead).then(|| space_before_word(&runs)).flatten() {
        Some((piece, true, _)) if piece == "body" => found.push(format!(
            "block[{i}]: this pattern writes \" +body\" with a plain \"+\", which repeats the space: write \" \\+body\""
        )),
        Some((_, _, written)) => found.push(format!(
            "block[{i}]: this pattern writes \"{written}\" with no \"/\" after the space, which never matches: after the \
             method, every word of a request starts with \"/\" or is +body"
        )),
        None => {}
    }
    let vhost = options.vhost_segment;
    if let Some(encoded) = encoded_slash(&runs, vhost) {
        found.push(if vhost {
            format!(
                "block[{i}]: this pattern writes \"{encoded}\", which never matches: the reader gives the default virtual \
                 host as the word \"/%2F\", in capitals, and refuses every other encoded \"/\""
            )
        } else {
            format!(
                "block[{i}]: this pattern writes \"{encoded}\", which never matches: the reader refuses an encoded \"/\" \
                 in a path"
            )
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_that_nests_past_any_rule_is_read_no_further() {
        let deep = "(?:".repeat(100_000);
        assert_eq!(parse(&deep).len(), 1);
        // No valid pattern has flags without ":"; such an opener is read as a plain group.
        assert_eq!(parse("(?i)x").len(), 1);
    }
}
