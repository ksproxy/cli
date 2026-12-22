//! How much work a run of a pattern on a text can be, from the two alone: the naming counts it before it runs one.

use super::engine::Piece;
use super::pattern::{
    ascii, class_end, context_escape, escape_at, group_opener, has_case_opener, holds, is, lazy_repeat_at, repeat_at,
    repeat_counts, units,
};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::rc::Rc;

/// The most written beginnings kept for one row of a pattern.
const MAX_LEADS: usize = 16;
/// The most ways counted: past it no count could hold the steps, so the answer is infinity, and the numbers stay exact.
const WAYS_LIMIT: f64 = 1e12;
/// The most steps of work on one pattern, and the deepest groups it reads: past them, the pattern does not fit.
const WAYS_STEPS: usize = 400_000;
const MAX_DEPTH: usize = 200;
/// The most pieces of patterns that are kept compiled, the oldest let go first.
const MAX_KEPT_PIECES: usize = 256;

/// The pattern holds something that is not read here, or is too much work.
struct Unfit;

type PieceKey = (bool, Vec<u16>);

#[derive(Default)]
struct Pieces {
    kept: HashMap<PieceKey, Rc<Piece>>,
    order: VecDeque<PieceKey>,
}

thread_local! {
    static PIECES: RefCell<Pieces> = RefCell::default();
}

fn piece_of(text: &[u16], ignore_case: bool) -> Result<Rc<Piece>, Unfit> {
    let key = (ignore_case, text.to_vec());
    PIECES.with_borrow_mut(|Pieces { kept, order }| {
        if let Some(piece) = kept.get(&key) {
            return Ok(piece.clone());
        }
        let piece = Rc::new(Piece::read(text, ignore_case).ok_or(Unfit)?);
        if order.len() >= MAX_KEPT_PIECES
            && let Some(oldest) = order.pop_front()
        {
            kept.remove(&oldest);
        }
        kept.insert(key.clone(), piece.clone());
        order.push_back(key);
        Ok(piece)
    })
}

/// The units that can come next, None for the end of the text; `open` when not all of them are written.
#[derive(Clone, Default)]
struct Next {
    units: BTreeSet<Option<u16>>,
    open: bool,
}

enum Test {
    Written(u16),
    Piece(Rc<Piece>),
}

impl Test {
    fn matches(&self, unit: u16) -> bool {
        match self {
            Test::Written(written) => *written == unit,
            Test::Piece(piece) => piece.matches(unit),
        }
    }
}

enum Kind {
    /// One unit of the text. A piece that writes its unit has it, never `.` and never with the flag `i`.
    Piece {
        test: Test,
        text: Vec<u16>,
    },
    Start,
    End,
    Group(Vec<Row>),
}

struct Node {
    kind: Kind,
    /// The least and the most of its repeat, when it has one.
    repeat: Option<(f64, f64)>,
    nullable: OnceCell<bool>,
    first: OnceCell<Rc<Next>>,
}

impl Node {
    fn written(&self) -> Option<u16> {
        match (&self.kind, self.repeat) {
            (
                Kind::Piece {
                    test: Test::Written(unit),
                    ..
                },
                None,
            ) => Some(*unit),
            _ => None,
        }
    }
}

/// The texts that a row can begin with, and whether they are the whole row.
type Leads = (Vec<Vec<u16>>, bool);

struct Row {
    nodes: Vec<Node>,
    leads: OnceCell<Rc<Leads>>,
}

#[derive(Default)]
struct Steps(Cell<usize>);

impl Steps {
    fn tick(&self, count: usize) -> Result<(), Unfit> {
        self.0.set(self.0.get() + count);
        if self.0.get() > WAYS_STEPS { Err(Unfit) } else { Ok(()) }
    }
}

/// The unit that a piece writes: itself, a sign after a backslash such as `\.`, and `\n`, `\r`, `\t`, `\f`, `\v`. Other
/// escapes, such as `\x41`, are not read as written.
fn written_unit(text: &[u16]) -> Option<u16> {
    match *text {
        [unit] => Some(unit),
        [_, unit] => match ascii(text, 1) {
            'n' => Some(10),
            'r' => Some(13),
            't' => Some(9),
            'f' => Some(12),
            'v' => Some(11),
            c if c.is_ascii_alphanumeric() => None,
            _ if is(text, 0, '\\') => Some(unit),
            _ => None,
        },
        _ => None,
    }
}

/// Reads a pattern as the alternatives of a group, each a row of nodes. It does not read a look-around, `\b`, `\B`, a
/// back reference, a class or a group that does not close, a repeat of nothing or of an anchor, and a piece that is no
/// pattern alone.
struct Reader<'a> {
    source: &'a [u16],
    ignore_case: bool,
    steps: &'a Steps,
    at: usize,
    depth: usize,
}

impl Reader<'_> {
    fn pattern(mut self) -> Result<Vec<Row>, Unfit> {
        let rows = self.alternatives()?;
        if self.at == self.source.len() {
            Ok(rows)
        } else {
            Err(Unfit)
        }
    }

    fn alternatives(&mut self) -> Result<Vec<Row>, Unfit> {
        let mut rows = vec![self.row()?];
        while is(self.source, self.at, '|') {
            self.at += 1;
            rows.push(self.row()?);
        }
        Ok(rows)
    }

    fn row(&mut self) -> Result<Row, Unfit> {
        let mut nodes = Vec::new();
        while self.at < self.source.len() && !is(self.source, self.at, '|') && !is(self.source, self.at, ')') {
            self.steps.tick(1)?;
            let kind = self.kind()?;
            let length = lazy_repeat_at(self.source, self.at);
            let mut repeat = None;
            if length > 0 {
                if matches!(kind, Kind::Start | Kind::End) {
                    return Err(Unfit);
                }
                repeat = Some(repeat_counts(self.source, self.at, repeat_at(self.source, self.at)));
                self.at += length;
            }
            nodes.push(Node {
                kind,
                repeat,
                nullable: OnceCell::new(),
                first: OnceCell::new(),
            });
        }
        Ok(Row {
            nodes,
            leads: OnceCell::new(),
        })
    }

    fn kind(&mut self) -> Result<Kind, Unfit> {
        let (source, start) = (self.source, self.at);
        match ascii(source, start) {
            '(' => {
                self.depth += 1;
                let look = ["(?=", "(?!", "(?<=", "(?<!"]
                    .iter()
                    .any(|opener| holds(source, start, opener));
                if look || self.depth > MAX_DEPTH {
                    return Err(Unfit);
                }
                self.at += group_opener(source, start, true);
                let rows = self.alternatives()?;
                if !is(source, self.at, ')') {
                    return Err(Unfit);
                }
                self.at += 1;
                self.depth -= 1;
                return Ok(Kind::Group(rows));
            }
            '^' => {
                self.at += 1;
                return Ok(Kind::Start);
            }
            '$' => {
                self.at += 1;
                return Ok(Kind::End);
            }
            '\\' => {
                self.at += escape_at(source, start);
                if context_escape(source, start) || self.at - start < 2 {
                    return Err(Unfit);
                }
            }
            '[' => {
                let end = class_end(source, start);
                if end >= source.len() {
                    return Err(Unfit);
                }
                self.at = end + 1;
            }
            '*' | '+' | '?' => return Err(Unfit),
            _ => self.at += 1,
        }
        let text = source.get(start..self.at).ok_or(Unfit)?;
        let written = if self.ignore_case || text == [u16::from(b'.')] {
            None
        } else {
            written_unit(text)
        };
        let test = match written {
            Some(unit) => Test::Written(unit),
            None => Test::Piece(piece_of(text, self.ignore_case)?),
        };
        Ok(Kind::Piece {
            test,
            text: text.to_vec(),
        })
    }
}

fn capped(n: f64) -> f64 {
    if n <= WAYS_LIMIT { n } else { f64::INFINITY }
}

/// `Math.max` and `Math.min`: not a number when one of the two is none.
fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.max(b) }
}

fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.min(b) }
}

struct Count<'a> {
    text: &'a [u16],
    ignore_case: bool,
    steps: &'a Steps,
    /// How often each unit stands in the text.
    counts: HashMap<u16, f64>,
    /// The longest run of units that a piece matches, by the text of the piece.
    runs: RefCell<HashMap<Vec<u16>, f64>>,
}

impl Count<'_> {
    fn count(&self, unit: u16) -> f64 {
        self.counts.get(&unit).copied().unwrap_or(0.0)
    }

    fn longest_run(&self, test: &Test, piece: &[u16]) -> Result<f64, Unfit> {
        if let Some(longest) = self.runs.borrow().get(piece) {
            return Ok(*longest);
        }
        self.steps.tick(self.text.len())?;
        let (mut longest, mut run) = (0u32, 0u32);
        for unit in self.text {
            run = if test.matches(*unit) { run + 1 } else { 0 };
            longest = longest.max(run);
        }
        let longest = f64::from(longest);
        self.runs.borrow_mut().insert(piece.to_vec(), longest);
        Ok(longest)
    }

    /// The most rounds that a repeated group can make: when each of its alternatives must take a written unit, as many as
    /// those units stand in the text, since each round takes one of its own; else its least and the length of the text.
    fn rounds(&self, rows: &[Row], least: f64) -> f64 {
        let mut needed = BTreeSet::new();
        for row in rows {
            let written = row.nodes.iter().filter_map(Node::written);
            let rarest = written.reduce(|rare, one| if self.count(one) < self.count(rare) { one } else { rare });
            match rarest {
                None => return least + self.text.len() as f64,
                Some(unit) => needed.insert(unit),
            };
        }
        needed.into_iter().map(|unit| self.count(unit)).sum()
    }

    fn union(&self, a: &Next, b: &Next) -> Result<Next, Unfit> {
        self.steps.tick(a.units.len() + b.units.len())?;
        Ok(Next {
            units: a.units.union(&b.units).copied().collect(),
            open: a.open || b.open,
        })
    }

    /// Whether a node can match nothing.
    fn nullable(node: &Node) -> bool {
        *node.nullable.get_or_init(|| {
            node.repeat.is_some_and(|(least, _)| least == 0.0)
                || match &node.kind {
                    Kind::Start => true,
                    Kind::Group(rows) => rows.iter().any(|row| row.nodes.iter().all(Self::nullable)),
                    _ => false,
                }
        })
    }

    /// The units that a node can start with.
    fn first(&self, node: &Node) -> Result<Rc<Next>, Unfit> {
        if let Some(first) = node.first.get() {
            return Ok(first.clone());
        }
        let mut first = Next::default();
        match &node.kind {
            Kind::Start => {}
            Kind::End => {
                first.units.insert(None);
            }
            Kind::Piece {
                test: Test::Written(unit),
                ..
            } => {
                first.units.insert(Some(*unit));
            }
            Kind::Piece { .. } => first.open = true,
            Kind::Group(rows) => {
                for row in rows {
                    let set = self.first_of_row(row)?;
                    self.steps.tick(set.units.len())?;
                    first.units.extend(&set.units);
                    first.open |= set.open;
                }
            }
        }
        Ok(node.first.get_or_init(|| Rc::new(first)).clone())
    }

    fn first_of_row(&self, row: &Row) -> Result<Next, Unfit> {
        let mut set = Next::default();
        for node in &row.nodes {
            set = self.union(&set, &*self.first(node)?)?;
            if !Self::nullable(node) {
                return Ok(set);
            }
        }
        self.union(&set, &Next::default())
    }

    /// Whether nothing of `next` passes the test: then a shorter count cannot go on.
    fn shut(&self, test: impl Fn(Option<u16>) -> bool, next: &Next) -> Result<bool, Unfit> {
        self.steps.tick(next.units.len())?;
        Ok(!next.open && !next.units.iter().any(|unit| test(*unit)))
    }

    /// The ways of a node that can go on to the rest, and those that end within the next written unit.
    fn node(&self, node: &Node, next: &Next) -> Result<(f64, f64), Unfit> {
        self.steps.tick(1)?;
        let rows = match &node.kind {
            Kind::Start | Kind::End => return Ok((1.0, 0.0)),
            Kind::Piece { test, text } => {
                let Some((least, most)) = node.repeat.filter(|(least, most)| least != most) else {
                    return Ok((1.0, 0.0));
                };
                let top = min(most, self.longest_run(test, text)?);
                let choices = max(top - least + 1.0, 1.0);
                let shut = self.shut(|unit| unit.is_some_and(|unit| test.matches(unit)), next)?;
                return Ok(if shut { (1.0, choices) } else { (choices, 0.0) });
            }
            Kind::Group(rows) => rows,
        };
        let Some((least, most)) = node.repeat else {
            return self.alternatives(rows, next);
        };
        let starts = self.first(node)?;
        let (live, inner) = self.alternatives(rows, &self.union(&starts, next)?)?;
        let dead = inner + rows.len() as f64 - 1.0;
        let top = min(most, self.rounds(rows, least));
        let choices = max(top - least + 1.0, 1.0);
        let shut = !starts.open && self.shut(|unit| starts.units.contains(&unit), next)?;
        if live == 1.0 {
            return Ok(if shut {
                (1.0, capped(top * dead + choices))
            } else {
                (choices, capped(top * dead))
            });
        }
        let ways = live.powf(least) * ((live.powf(choices) - 1.0) / (live - 1.0));
        Ok((capped(ways), capped(top * dead)))
    }

    fn row(&self, row: &Row, next: &Next) -> Result<(f64, f64), Unfit> {
        let (mut live, mut dead) = (1.0, 0.0);
        let mut after = next.clone();
        for node in row.nodes.iter().rev() {
            let (node_live, node_dead) = self.node(node, &after)?;
            live = capped(live * node_live);
            dead = capped(dead + node_dead);
            let first = self.first(node)?;
            after = if Self::nullable(node) {
                self.union(&first, &after)?
            } else {
                (*first).clone()
            };
        }
        Ok((live, dead))
    }

    /// The written texts that a row can begin with, at most MAX_LEADS, and whether the whole row is written.
    fn leads(&self, row: &Row) -> Result<Rc<Leads>, Unfit> {
        if let Some(leads) = row.leads.get() {
            return Ok(leads.clone());
        }
        let mut texts: Vec<Vec<u16>> = vec![Vec::new()];
        let mut whole = !self.ignore_case;
        for node in if whole { row.nodes.as_slice() } else { &[] } {
            let mut more: Option<Vec<Vec<u16>>> = node.written().map(|unit| vec![vec![unit]]);
            if let (None, Kind::Group(rows)) = (node.repeat, &node.kind)
                && rows.len() <= MAX_LEADS
            {
                let inner = rows.iter().map(|row| self.leads(row)).collect::<Result<Vec<_>, _>>()?;
                if inner.iter().all(|leads| leads.1) {
                    more = Some(inner.iter().flat_map(|leads| leads.0.iter().cloned()).collect());
                }
            }
            let Some(more) = more.filter(|more| texts.len() * more.len() <= MAX_LEADS) else {
                whole = false;
                break;
            };
            texts = texts
                .iter()
                .flat_map(|start| more.iter().map(move |added| [start.as_slice(), added].concat()))
                .collect();
            self.steps.tick(texts.len())?;
        }
        Ok(row.leads.get_or_init(|| Rc::new((texts, whole))).clone())
    }

    /// For each row, at most the sum of the live ways of the rows that can go on at the same place: itself, and each row
    /// with a beginning that starts one of its own or that one of its own starts. The beginnings go into a trie: those on
    /// the way to a beginning start it, those below its end it starts.
    fn together(&self, counted: &[(f64, Rc<Leads>)]) -> Result<f64, Unfit> {
        #[derive(Default)]
        struct Place {
            kids: HashMap<u16, usize>,
            here: f64,
            below: f64,
        }
        let mut places = vec![Place::default()];
        for (live, leads) in counted {
            for start in &leads.0 {
                let mut at = 0;
                for unit in start {
                    self.steps.tick(1)?;
                    let known = places.get(at).and_then(|place| place.kids.get(unit).copied());
                    at = known.unwrap_or_else(|| {
                        let kid = places.len();
                        places.push(Place::default());
                        if let Some(place) = places.get_mut(at) {
                            place.kids.insert(*unit, kid);
                        }
                        kid
                    });
                }
                if let Some(place) = places.get_mut(at) {
                    place.here += live;
                }
            }
        }
        // Each place stands after the one above it, so from the end the places below are summed first.
        for at in (0..places.len()).rev() {
            let below = places.get(at).map_or(0.0, |place| {
                let kids = place.kids.values().filter_map(|kid| places.get(*kid));
                kids.fold(place.here, |sum, kid| sum + kid.below)
            });
            if let Some(place) = places.get_mut(at) {
                place.below = below;
            }
        }
        let mut most = 0.0;
        for (live, leads) in counted {
            let mut sum = *live;
            for start in &leads.0 {
                let (mut at, mut above) = (0, 0.0);
                for unit in start {
                    self.steps.tick(1)?;
                    let Some(place) = places.get(at) else { break };
                    above += place.here;
                    at = place.kids.get(unit).copied().unwrap_or(at);
                }
                self.steps.tick(leads.0.len())?;
                let own = leads
                    .0
                    .iter()
                    .filter(|other| other.starts_with(start) || start.starts_with(other));
                let own = own.count() as f64;
                sum += above + places.get(at).map_or(0.0, |place| place.below) - own * live;
            }
            most = max(most, capped(sum));
        }
        Ok(most)
    }

    fn alternatives(&self, rows: &[Row], next: &Next) -> Result<(f64, f64), Unfit> {
        let mut counted = Vec::with_capacity(rows.len());
        let mut most_dead = 0.0;
        for row in rows {
            let (live, dead) = self.row(row, next)?;
            most_dead = max(most_dead, dead);
            counted.push((live, self.leads(row)?));
        }
        Ok((self.together(&counted)?, most_dead))
    }
}

/// An upper bound of the work of a backtracking run of the pattern on the text, from start to end, in ways: each way a
/// read of the pattern and the text. Infinity, which no count holds, for a pattern that is not read here and for a number
/// past WAYS_LIMIT. Its cost is one scan of the pattern, with no loop over the counts of a repeat. A part of the pattern
/// gives live and dead: live bounds the ways of matching it that can each go on to the rest; dead the ways, for each of
/// those, that end within the next written unit, at a cost of no more than a way. Why each is an upper bound:
/// - A piece or an anchor without a repeat, or with one count: one way to match it.
/// - A repeated piece takes one unit each time, so it takes at most the longest run of the text that it matches: one way
///   for each count it can then take. When every unit that can come next is written and the piece does not match it, only
///   the longest count can go on; the other counts are dead.
/// - A row picks a way of each part, so live is the product, and dead adds up along the row.
/// - Alternatives: at one place only those whose written beginnings are one the start of the other can both go on, so live
///   is the most, for one alternative, of the sum of the live of those it meets.
/// - A repeated group: a round past its least count takes a unit, else the match stops. Each round has the live of its
///   alternatives, so live is the sum of live to the power of each count; each round may try every alternative again.
///
/// The total is live times one and dead.
pub fn run_ways(source: &str, text: &str) -> f64 {
    counted_ways(&units(source), &units(text)).0
}

/// `run_ways`, and the steps of work that it made.
pub(super) fn counted_ways(source: &[u16], text: &[u16]) -> (f64, usize) {
    let steps = Steps::default();
    let ignore_case = has_case_opener(source);
    let mut counts = HashMap::new();
    for unit in text {
        *counts.entry(*unit).or_insert(0.0) += 1.0;
    }
    let count = Count {
        text,
        ignore_case,
        steps: &steps,
        counts,
        runs: RefCell::default(),
    };
    let ways = || {
        let reader = Reader {
            source,
            ignore_case,
            steps: &steps,
            at: 0,
            depth: 0,
        };
        let end = Next {
            units: BTreeSet::from([None]),
            open: false,
        };
        let (live, dead) = count.alternatives(&reader.pattern()?, &end)?;
        Ok::<f64, Unfit>(capped(live * (1.0 + dead)))
    };
    let ways = ways().unwrap_or(f64::INFINITY);
    (ways, steps.0.get())
}
