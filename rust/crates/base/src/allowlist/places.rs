//! Where a pattern writes a word: as itself or with its signs escaped, standing alone.

use super::pattern::{Spans, ascii, find, holds, is, units};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

/// Signs that do not match themselves, so a word holds one only where the pattern escapes it.
const NOT_ITSELF: &str = "\\^$*+?()[]{}|";
/// The count of `named_in_pattern`, which only scans for places.
const PLACES_COUNT: f64 = 100_000.0;
/// The most places of one word in an alternative; a word written more often is not named.
const MAX_PLACES: usize = 64;
/// The most pattern sources whose readings are kept, and the most units of them together.
const MAX_KEPT_SOURCES: usize = 256;
const MAX_KEPT_UNITS: usize = 1_000_000;
/// The most steps of `starts_alone` and `ends_alone` from group to group. A pattern with more groups in a row is not
/// sure, so a word beside them is not named. Each step is a call inside the last one, and a stack has an end.
const MOST_LOOKS: usize = 1000;

/// What is left of a count, and whether it is used up.
#[derive(Debug, Clone)]
pub(super) struct Budget {
    pub left: f64,
    pub out: bool,
}

impl Budget {
    pub fn new(left: f64) -> Budget {
        Budget { left, out: false }
    }

    /// Takes an amount: false, and the count used up, when it is not left.
    pub fn charge(&mut self, amount: f64) -> bool {
        if self.out || amount > self.left {
            self.out = true;
            return false;
        }
        self.left -= amount;
        true
    }
}

/// Reads the edges of a word. `known` holds the places worked out; one that is met again while it is being worked out
/// is no: not sure.
struct Edges<'a> {
    spans: &'a Spans,
    source: &'a [u16],
    known: HashMap<isize, bool>,
    looks: usize,
}

impl<'a> Edges<'a> {
    fn new(spans: &'a Spans, source: &'a [u16]) -> Self {
        Edges {
            spans,
            source,
            known: HashMap::new(),
            looks: 0,
        }
    }

    fn is(&self, at: isize, ch: char) -> bool {
        usize::try_from(at).is_ok_and(|at| is(self.source, at, ch))
    }

    fn escaped(&self, at: isize) -> bool {
        usize::try_from(at).is_ok_and(|at| escaped_at(self.source, at))
    }

    /// The answer for a place, worked out once by `work`.
    fn once(&mut self, at: isize, work: impl FnOnce(&mut Self) -> bool) -> bool {
        if let Some(known) = self.known.get(&at) {
            return *known;
        }
        if self.looks >= MOST_LOOKS {
            return false;
        }
        self.known.insert(at, false);
        self.looks += 1;
        let alone = work(self);
        self.looks -= 1;
        self.known.insert(at, alone);
        alone
    }

    /// Whether what a match reads from `at` on starts with a space or the end of the text, whatever path it takes
    /// through the groups: the end of the pattern, a `|` outside every group, a space or a `$`; past a space that may be
    /// missing, what follows it; at the `|` or `)` of a group, what follows the group and, when it may repeat, each of
    /// its alternatives; at the `(` of a group each of its alternatives and, when it may be left out, what follows it.
    /// Anything else is no.
    fn starts_alone(&mut self, at: isize) -> bool {
        if at == self.source.len() as isize || self.spans.is_top_bar(at) {
            return true;
        }
        self.once(at, |this| {
            let spans = this.spans;
            if let Some(end) = spans.optional.get(&at) {
                return this.starts_alone(*end);
            }
            if let Some(left) = spans.group(&spans.bar, at).or_else(|| spans.group(&spans.close, at)) {
                return this.starts_alone(left.after)
                    && (left.max <= 1.0 || left.begins().all(|at| this.starts_alone(at)));
            }
            if let Some(entered) = spans.group(&spans.open, at) {
                return entered.begins().all(|at| this.starts_alone(at))
                    && (entered.min > 0.0 || this.starts_alone(entered.after));
            }
            // `at` is never escaped here: it follows the word, an opener, a `|`, a repeat or a space.
            this.is(at, '$') || this.is(at, ' ')
        })
    }

    /// The mirror: whether what a match has read up to `at`, included, ends with a space or the start of the text.
    fn ends_alone(&mut self, at: isize) -> bool {
        if at == -1 || self.spans.is_top_bar(at) {
            return true;
        }
        self.once(at, |this| {
            let spans = this.spans;
            if let Some(start) = spans.optional_before.get(&at) {
                return this.ends_alone(start - 1);
            }
            let entered = spans
                .group(&spans.bar, at)
                .or_else(|| spans.group(&spans.opened, at + 1));
            if let Some(entered) = entered {
                return this.ends_alone(entered.start - 1)
                    && (entered.max <= 1.0 || entered.ends().all(|at| this.ends_alone(at - 1)));
            }
            if let Some(left) = spans.group(&spans.closed, at + 1) {
                return left.ends().all(|at| this.ends_alone(at - 1))
                    && (left.min > 0.0 || this.ends_alone(left.start - 1));
            }
            (this.is(at, '^') || this.is(at, ' ')) && !this.escaped(at)
        })
    }
}

/// Whether the unit at `at` is escaped: an odd number of backslashes right before it.
fn escaped_at(source: &[u16], at: usize) -> bool {
    let before = source.get(..at).unwrap_or_default();
    before
        .iter()
        .rev()
        .take_while(|unit| **unit == u16::from(b'\\'))
        .count()
        % 2
        == 1
}

/// A word to look for.
struct Word {
    units: Vec<u16>,
    /// A word made only of dots is written only with each dot escaped.
    only_dots: bool,
}

impl Word {
    fn new(word: &str) -> Word {
        Word {
            units: units(word),
            only_dots: !word.is_empty() && word.bytes().all(|b| b == b'.'),
        }
    }

    /// The end of the word written from `at` on. Each unit is written as itself or after a backslash; a sign of the
    /// syntax only after one, and a letter or a digit never after one, since there the backslash makes a class or a
    /// special character.
    fn end(&self, source: &[u16], at: usize) -> Option<usize> {
        let mut i = at;
        for (k, unit) in self.units.iter().enumerate() {
            let ch = ascii(&self.units, k);
            let sign = ch != '\0' && NOT_ITSELF.contains(ch);
            if source.get(i) == Some(unit) && !self.only_dots && !sign {
                i += 1;
            } else if is(source, i, '\\') && source.get(i + 1) == Some(unit) && !ch.is_ascii_alphanumeric() {
                i += 2;
            } else {
                return None;
            }
        }
        Some(i)
    }
}

/// Whether a unit from `from` to `to` is inside or on a class.
fn touches_class(spans: &Spans, from: isize, to: usize) -> bool {
    let cover = |at: usize| spans.class_cover.get(at).copied().unwrap_or(0);
    let last = to.min(spans.class_cover.len().saturating_sub(1));
    let first = usize::try_from(from).unwrap_or(0);
    let before = first.checked_sub(1).map_or(0, cover);
    first <= last && cover(last) > before
}

/// Where a pattern writes a word: from the first unit to the one after the last.
pub(super) type Place = (usize, usize);

/// The places that write the word as a whole word. Neither the word nor a unit next to it may be inside or on
/// a class.
///
/// Without a budget, for `written_in_pattern`: before the word the start, a space, `(`, `(?:`, `|` or `^`, after it the
/// end, a space, `)`, `|` or `$`, none of them escaped, and not inside a group that the match may do without.
///
/// With a budget, for the naming: the word stands alone, whatever path the match takes through the groups around it. The
/// scan counts: the pattern once, and the word at each place tried. More than MAX_PLACES places: no place. When the
/// budget is used up, the places found before it; it stays used up, so the naming then names nothing.
pub(super) fn word_places(word: &str, source: &[u16], spans: &Spans, mut budget: Option<&mut Budget>) -> Vec<Place> {
    if word.is_empty()
        || budget
            .as_mut()
            .is_some_and(|budget| !budget.charge(source.len() as f64))
    {
        return Vec::new();
    }
    let word = Word::new(word);
    let has_backslash = source.contains(&u16::from(b'\\'));
    let has_sign = (0..word.units.len()).any(|k| {
        let ch = ascii(&word.units, k);
        ch != '\0' && NOT_ITSELF.contains(ch)
    });
    // Without a backslash in the pattern and none needed by the word, only a place that holds the word is tried.
    let plain = !word.only_dots && !has_backslash && !has_sign;
    let tried = |at: &usize| {
        if plain {
            source.get(*at..).is_some_and(|rest| rest.starts_with(&word.units))
        } else {
            source.get(*at) == word.units.first() || is(source, *at, '\\')
        }
    };
    let free = |at: usize, signs: &str| {
        let ch = ascii(source, at);
        ch != '\0' && signs.contains(ch) && !escaped_at(source, at)
    };
    let named = budget.is_some();
    let mut places = Vec::new();
    for at in (0..source.len()).filter(tried) {
        if let Some(budget) = budget.as_mut()
            && !budget.charge(word.units.len() as f64)
        {
            break;
        }
        let Some(end) = word.end(source, at) else {
            continue;
        };
        let alone = if named {
            Edges::new(spans, source).ends_alone(at as isize - 1)
                && Edges::new(spans, source).starts_alone(end as isize)
        } else {
            let opens = at == 0
                || free(at - 1, " (|^")
                || at
                    .checked_sub(3)
                    .is_some_and(|open| holds(source, open, "(?:") && !escaped_at(source, open));
            opens && (end == source.len() || free(end, " )|$"))
        };
        if !alone || touches_class(spans, at as isize - 1, end) {
            continue;
        }
        if !named && spans.skippable.iter().any(|(start, close)| *start < at && at < *close) {
            continue;
        }
        places.push((at, end));
    }
    if named && places.len() > MAX_PLACES {
        places.clear();
    }
    places
}

/// Whether the pattern holds the word as a whole word, by its text alone: see `word_places`. The word may be written
/// with its signs escaped: `\$out`, `logs\.old`. `match_named` also asks whether the place is what matched the argument.
pub fn written_in_pattern(word: &str, source: &str) -> bool {
    let source = units(source);
    !word_places(word, &source, &Spans::of(&source), None).is_empty()
}

/// Whether the pattern has a place that spells the word standing alone, as the naming reads it, in one of its
/// alternatives outside every group. None when the count ran out before a place was found: then the answer is not known,
/// and a caller takes its safe side. Some(false) for a word with a line break, and for a pattern in which nothing is ever
/// named (`Spans::contextual`).
///
/// It is the half of the naming that needs no command. Some(false) means that no command can ever get this word named by
/// this rule. The other way round does not always hold: a place in an alternative that can never match gives true too.
pub fn named_in_pattern(word: &str, source: &str) -> Option<bool> {
    let reading = reading_of(source);
    let Some(alternatives) = reading.as_ref() else {
        return Some(false);
    };
    if word.contains('\n') {
        return Some(false);
    }
    let mut budget = Budget::new(PLACES_COUNT);
    for (alternative, spans) in alternatives {
        if !word_places(word, alternative, spans, Some(&mut budget)).is_empty() {
            return Some(true);
        }
        if budget.out {
            return None;
        }
    }
    Some(false)
}

/// The alternatives of a pattern outside every group.
pub(super) fn alternatives_of(source: &[u16], spans: &Spans) -> Vec<Vec<u16>> {
    let ends = spans.bars.iter().copied().chain([source.len()]);
    let starts = [0].into_iter().chain(spans.bars.iter().map(|bar| bar + 1));
    let cuts = starts.zip(ends);
    cuts.map(|(start, end)| source.get(start..end).unwrap_or_default().to_vec())
        .collect()
}

/// Each alternative with its spans; None for a pattern in which nothing is ever named.
type Reading = Option<Vec<(Vec<u16>, Spans)>>;

#[derive(Default)]
struct Kept {
    readings: HashMap<String, Rc<Reading>>,
    order: VecDeque<(String, usize)>,
    units: usize,
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::default();
    static MADE: Cell<usize> = const { Cell::new(0) };
}

/// The reading of a pattern for `named_in_pattern`, which is asked for many words of one source: the last ones are kept,
/// the oldest let go first, and the one read last always.
fn reading_of(source: &str) -> Rc<Reading> {
    KEPT.with_borrow_mut(|kept| {
        if let Some(reading) = kept.readings.get(source) {
            return reading.clone();
        }
        MADE.set(MADE.get() + 1);
        let source_units = units(source);
        let spans = Spans::of(&source_units);
        let reading = Rc::new((!spans.contextual).then(|| {
            let alternatives = alternatives_of(&source_units, &spans).into_iter();
            alternatives
                .map(|one| (Spans::of(&one), one))
                .map(|(spans, one)| (one, spans))
                .collect()
        }));
        while kept.order.len() >= MAX_KEPT_SOURCES || kept.units + source_units.len() > MAX_KEPT_UNITS {
            let Some((oldest, length)) = kept.order.pop_front() else {
                break;
            };
            kept.readings.remove(&oldest);
            kept.units -= length;
        }
        kept.readings.insert(source.to_owned(), reading.clone());
        kept.order.push_back((source.to_owned(), source_units.len()));
        kept.units += source_units.len();
        reading
    })
}

/// How many readings this thread has made: for the tests, which count them.
pub fn naming_readings() -> usize {
    MADE.get()
}

/// Whether the pattern writes a negative look-around, also escaped.
pub(crate) fn has_negative_look(source: &str) -> bool {
    let source = units(source);
    find(&source, "(?!") || find(&source, "(?<!")
}
