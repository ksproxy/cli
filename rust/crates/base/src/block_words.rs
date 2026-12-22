//! src/kinds/command/block-words.js: the warnings of a block rule that surely never matches a command of the command and
//! kafka kinds. The words of such a command hold no empty word, no tab, no line break and no control character, and a
//! regex rule sees them joined by single spaces. A warning is given only where that is sure; a rule that may match gets
//! none.

use crate::allowlist::{MAX_REGEX_INPUT, compiles, is_regex_rule, regex_source};
use crate::js;

/// One unit of a pattern, and how often its repeat lets it match at least.
struct Item {
    kind: Kind,
    min: f64,
}

enum Kind {
    /// A plain character, a sign after a backslash, and `\t`, `\n` and `\r`.
    Literal(char),
    /// `look`: whether it is a look-around.
    Group {
        look: bool,
        alternatives: Vec<Vec<Item>>,
    },
    Anchor,
    /// A class, a dot, any other escape.
    Other,
}

/// Reads a pattern that compiles as a list of alternatives. By character, not by unit: only spaces, tabs and line breaks
/// are asked for.
struct Reader {
    source: Vec<char>,
    at: usize,
}

impl Reader {
    fn get(&self, at: usize) -> char {
        self.source.get(at).copied().unwrap_or('\0')
    }

    fn is(&self, at: usize, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(i, c)| self.source.get(at + i) == Some(&c))
    }

    fn run(&self, at: usize, test: impl Fn(char) -> bool) -> usize {
        self.source.iter().skip(at).take_while(|c| test(**c)).count()
    }

    /// Goes past the opener of a group after its `(`, and gives whether it is a look-around.
    fn opener(&mut self) -> bool {
        if self.get(self.at) != '?' {
            return false;
        }
        let after = self.at + 1;
        for look in ["=", "!", "<=", "<!"] {
            if self.is(after, look) {
                self.at = after + look.len();
                return true;
            }
        }
        // A name, or flags.
        let end = match self.get(after) {
            '<' => '>',
            _ => ':',
        };
        self.at = after + self.run(after, |c| c != end) + 1;
        false
    }

    /// The least count of the repeat here, which it goes past; 1 for none.
    fn repeat(&mut self) -> f64 {
        let digits = |at| self.run(at, |c| c.is_ascii_digit());
        let (min, length) = match self.get(self.at) {
            '*' | '?' => (0.0, 1),
            '+' => (1.0, 1),
            '{' => {
                let least = digits(self.at + 1);
                let mut end = self.at + 1 + least;
                if self.get(end) == ',' {
                    end += 1 + digits(end + 1);
                }
                if least == 0 || self.get(end) != '}' {
                    return 1.0;
                }
                let number: String = self.source.iter().skip(self.at + 1).take(least).collect();
                (number.parse().unwrap_or(f64::INFINITY), end + 1 - self.at)
            }
            _ => return 1.0,
        };
        self.at += length;
        if self.get(self.at) == '?' {
            self.at += 1;
        }
        min
    }

    fn escape(&mut self) -> Kind {
        let c = self.get(self.at + 1);
        let hex = |from: usize, count: usize| (from..from + count).all(|at| self.get(at).is_ascii_hexdigit());
        let length = match c {
            'x' if hex(self.at + 2, 2) => 4,
            'u' if hex(self.at + 2, 4) => 6,
            'c' if self.get(self.at + 2).is_ascii_alphabetic() => 3,
            'k' if self.get(self.at + 2) == '<' => {
                let name = self.run(self.at + 2, |c| c != '>');
                if self.at + 2 + name < self.source.len() {
                    name + 3
                } else {
                    2
                }
            }
            _ => 2,
        };
        self.at += length;
        match c {
            _ if length > 2 => Kind::Other,
            't' => Kind::Literal('\t'),
            'n' => Kind::Literal('\n'),
            'r' => Kind::Literal('\r'),
            c if c.is_ascii_alphanumeric() => Kind::Other,
            c => Kind::Literal(c),
        }
    }

    fn class(&mut self) {
        self.at += if self.get(self.at + 1) == '^' { 2 } else { 1 };
        while self.at < self.source.len() && self.get(self.at) != ']' {
            self.at += if self.get(self.at) == '\\' { 2 } else { 1 };
        }
        self.at += 1;
    }

    fn alternatives(&mut self) -> Vec<Vec<Item>> {
        let mut found = Vec::new();
        let mut row = Vec::new();
        while self.at < self.source.len() && self.get(self.at) != ')' {
            let kind = match self.get(self.at) {
                '|' => {
                    self.at += 1;
                    found.push(std::mem::take(&mut row));
                    continue;
                }
                '(' => {
                    self.at += 1;
                    let look = self.opener();
                    let alternatives = self.alternatives();
                    self.at += 1;
                    Kind::Group { look, alternatives }
                }
                '[' => {
                    self.class();
                    Kind::Other
                }
                '\\' => self.escape(),
                c => {
                    self.at += 1;
                    match c {
                        '^' | '$' => Kind::Anchor,
                        '.' => Kind::Other,
                        c => Kind::Literal(c),
                    }
                }
            };
            let min = self.repeat();
            row.push(Item { kind, min });
        }
        found.push(row);
        found
    }
}

impl Item {
    /// Whether every match goes through this character at least once.
    fn is(&self, character: char) -> bool {
        self.min >= 1.0 && matches!(self.kind, Kind::Literal(c) if c == character)
    }

    /// The one alternative of a group that must match at least once.
    fn required(&self) -> Option<&[Item]> {
        match &self.kind {
            Kind::Group {
                look: false,
                alternatives,
            } if self.min >= 1.0 => only(alternatives),
            _ => None,
        }
    }
}

fn only(alternatives: &[Vec<Item>]) -> Option<&[Item]> {
    match alternatives {
        [one] => Some(one),
        _ => None,
    }
}

/// The runs of items that every match goes through: this one, and inside it, again and again, the one alternative of a
/// group that must match at least once.
fn required_runs<'a>(items: &'a [Item], runs: &mut Vec<&'a [Item]>) {
    runs.push(items);
    for inside in items.iter().filter_map(Item::required) {
        required_runs(inside, runs);
    }
}

/// The first or last item of a run that every match goes through, past anchors and into a group that must match once.
fn edge_item(items: &[Item], last: bool) -> Option<&Item> {
    let mut list = items.iter().filter(|item| !matches!(item.kind, Kind::Anchor));
    let item = if last { list.next_back() } else { list.next() }?;
    match item.required() {
        Some(inside) => edge_item(inside, last),
        None => Some(item),
    }
}

/// The text for a pattern that surely never matches, or None. Only characters that every match goes through count: no
/// alternative at the top level, no class, no optional part and no look-around. The first fault found is told, in the
/// order start, end, two spaces, tab, line break.
fn never_matches(source: &str) -> Option<&'static str> {
    // A rule of an inventory compiles. The reader needs that, and its depth has a limit then.
    if !compiles(source) {
        return None;
    }
    let mut reader = Reader {
        source: source.chars().collect(),
        at: 0,
    };
    let alternatives = reader.alternatives();
    let top = only(&alternatives)?;
    let mut runs = Vec::new();
    required_runs(top, &mut runs);
    let edge_is_space = |last| edge_item(top, last).is_some_and(|item| item.is(' '));
    let any = |character: char| runs.iter().any(|run| run.iter().any(|item| item.is(character)));
    let two_spaces = |run: &&[Item]| {
        let next = run.iter().skip(1).map(Some).chain([None]);
        run.iter()
            .zip(next)
            .any(|(item, next)| item.is(' ') && (item.min >= 2.0 || next.is_some_and(|n| n.is(' '))))
    };
    if edge_is_space(false) {
        return Some(
            "this pattern starts with a space, which never matches: the words of a command never start with a space",
        );
    }
    if edge_is_space(true) {
        return Some(
            "this pattern ends with a space, which never matches: the words of a command never end with a space",
        );
    }
    if runs.iter().any(two_spaces) {
        return Some(
            "this pattern writes two spaces in a row, which never match: the words of a command are joined by single spaces",
        );
    }
    if any('\t') {
        return Some(
            "this pattern writes a tab, which never matches: the words of a command hold no tab and are joined by single spaces",
        );
    }
    if any('\n') || any('\r') {
        return Some(
            "this pattern writes a line break, which never matches: the words of a command hold no line break",
        );
    }
    None
}

/// The words of a word rule.
pub fn rule_words(rule: &str) -> Vec<&str> {
    let trimmed = js::trim(rule);
    if trimmed.is_empty() {
        return vec![""];
    }
    trimmed.split(js::is_space).filter(|word| !word.is_empty()).collect()
}

/// The text of the warning for a block rule that surely never matches, whatever the kind, or None: a regex rule that
/// writes what no command holds, or a word rule with a control character, since a command with one is refused before the
/// block list.
pub fn never_blocks_text(rule: &str) -> Option<String> {
    if is_regex_rule(rule) {
        // A command over the limit is refused for every regex rule, so even such a pattern blocks that command.
        return never_matches(regex_source(rule)).map(|text| {
            format!(
                "{text} (a command whose words joined are over {MAX_REGEX_INPUT} characters is blocked by every regex \
                 rule anyway)"
            )
        });
    }
    let has_control = rule_words(rule)
        .iter()
        .any(|word| word.chars().any(|c| c != '\t' && c.is_control()));
    has_control.then(|| {
        "this rule never blocks anything: it holds a control character, and a command with a control character is refused"
            .to_owned()
    })
}

#[cfg(test)]
mod tests;
