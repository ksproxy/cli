//! Which words of a command a rule names: a check refuses some words unless the rule that allows the call names them.

use super::MAX_WAYS;
use super::engine::{Found, Pattern, compile_checked};
use super::pattern::{Spans, units};
use super::places::{Budget, Place, alternatives_of, word_places};
use super::ways::counted_ways;
use super::words::{is_regex_rule, match_words, regex_source, rule_tokens};
use super::{MATCH_TIME, MAX_REGEX_INPUT, NAMING_GUARD};
use crate::js;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The count of the naming of one decision: the units of pattern and text that its runs read, RUN_CHARGE for each call
/// that makes runs, and the units of the pattern that its scans for places read. It is worked out before any run, so it
/// does not depend on time: a busy machine counts the same.
const NAMING_COUNT: f64 = 60_000.0;
/// What one call of `naming_batch` counts besides its units. Node pays a thread there. Rust does not, but it must name
/// what Node names.
const RUN_CHARGE: f64 = 1000.0;
/// The steps of a backtracking run that one unit of the count stands for.
const RUN_STEPS: f64 = 500.0;

/// For each argument, whether a way of matching names it.
type Vector = Vec<bool>;

/// A regex rule that ran out of time in a decision: its naming, or a match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Slow {
    pub rule: String,
    pub naming: bool,
}

/// The count and the time guard of the naming of one decision.
#[derive(Debug)]
struct NamingBudget {
    count: Budget,
    /// Whether the guard ran out. It then stays used up for the rest of the decision.
    slow: bool,
    used: Duration,
}

impl NamingBudget {
    fn new() -> Rc<RefCell<NamingBudget>> {
        Rc::new(RefCell::new(NamingBudget {
            count: Budget::new(NAMING_COUNT),
            slow: false,
            used: Duration::ZERO,
        }))
    }
}

/// What a decision keeps while it runs. A decision is one call that never waits, so it stays on its thread, and the
/// matchers and checks of the kinds need not hand this through.
#[derive(Default)]
struct Deciding {
    slow: Vec<Slow>,
    /// The regex rules whose naming used up the count.
    long: Vec<String>,
    /// The ways of naming found, by rule and command.
    memo: HashMap<(String, Vec<String>), Vec<Vector>>,
    budget: Option<Rc<RefCell<NamingBudget>>>,
}

thread_local! {
    static DECIDING: RefCell<Option<Deciding>> = const { RefCell::new(None) };
    /// The time that the next naming calls take besides their own, for the tests of the guard.
    static LATE: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// Runs work as one decision, and gives the regex rules that were too slow and too long in it. A decision inside another,
/// made by a check or a match, keeps lists of its own but shares the count and the guard of the outer one, so that no
/// check can make the naming of one decision longer. The state of the outer one is given back after, also when work
/// panics.
pub(super) fn as_decision<T>(work: impl FnOnce() -> T) -> (T, Vec<Slow>, Vec<String>) {
    struct Outer(Option<Deciding>);
    impl Drop for Outer {
        fn drop(&mut self) {
            DECIDING.set(self.0.take());
        }
    }
    let outer = DECIDING.take();
    let budget = outer.as_ref().and_then(|outer| outer.budget.clone());
    let inner = Deciding {
        budget: Some(budget.unwrap_or_else(NamingBudget::new)),
        ..Deciding::default()
    };
    let outer = Outer(outer);
    DECIDING.set(Some(inner));
    let result = work();
    let inner = DECIDING.take().unwrap_or_default();
    drop(outer);
    (result, inner.slow, inner.long)
}

/// Changes the state of the decision that runs, if one does.
fn note(change: impl FnOnce(&mut Deciding)) {
    DECIDING.with_borrow_mut(|deciding| {
        if let Some(deciding) = deciding {
            change(deciding);
        }
    });
}

/// Whether a regex rule matches the arguments joined by spaces. One over the limits of length or time, and one that does
/// not compile, matches nothing; a slow one is noted for the refusal.
pub(super) fn matches_regex(args: &[String], rule: &str) -> bool {
    let joined = units(&args.join(" "));
    if joined.len() > MAX_REGEX_INPUT {
        return false;
    }
    let Some(pattern) = compile_checked(regex_source(rule)) else {
        return false;
    };
    match pattern.find_within(&joined, MATCH_TIME) {
        Found::Yes(_) => true,
        Found::No => false,
        Found::TooSlow => {
            note(|deciding| {
                deciding.slow.push(Slow {
                    rule: rule.to_owned(),
                    naming: false,
                });
            });
            false
        }
    }
}

type Job = (Vec<u16>, Rc<Vec<u16>>);

/// Plain naming runs: whether each pattern, from start to end, matches its text. They count the units of their patterns
/// and texts, the steps that `counted_ways` says each may try, and RUN_CHARGE for the call, all before any run is made.
/// None when that is not left, and the count is then used up; None too, with `slow` set, when the time guard runs out.
fn naming_batch(jobs: &[Job], budget: &RefCell<NamingBudget>) -> Option<Vec<bool>> {
    let mut budget = budget.borrow_mut();
    // Each run is estimated only while the sum fits in what is left.
    let mut amount = RUN_CHARGE;
    for (pattern, text) in jobs {
        let length = (pattern.len() + text.len()) as f64;
        amount += length;
        if budget.count.out || amount > budget.count.left {
            break;
        }
        amount += (counted_ways(pattern, text).0 * length / RUN_STEPS).ceil();
    }
    if !budget.count.charge(amount) {
        return None;
    }
    let started = Instant::now();
    let results = NAMING_GUARD
        .checked_sub(budget.used)
        .filter(|left| !left.is_zero())
        .and_then(|left| {
            let until = started + left;
            let run = |(pattern, text): &Job| {
                if Instant::now() >= until {
                    return None;
                }
                match Pattern::whole(pattern).ok()?.find(text, until) {
                    Found::Yes(_) => Some(true),
                    Found::No => Some(false),
                    Found::TooSlow => None,
                }
            };
            jobs.iter().map(run).collect::<Option<Vec<bool>>>()
        });
    budget.used += started.elapsed() + LATE.take();
    budget.slow |= results.is_none();
    results
}

/// The stand-in of an argument: a line break, its index, a line break. No argument holds a line break, so it is found
/// only there.
fn stand_in_text(args: &[String], set: &[usize]) -> Rc<Vec<u16>> {
    let words = args.iter().enumerate().map(|(i, arg)| {
        if set.contains(&i) {
            format!("\n{i}\n")
        } else {
            arg.clone()
        }
    });
    Rc::new(units(&words.collect::<Vec<_>>().join(" ")))
}

/// The naming of one alternative of a pattern.
struct Naming<'a> {
    args: &'a [String],
    source: &'a [u16],
    places: HashMap<&'a str, Vec<Place>>,
    budget: &'a RefCell<NamingBudget>,
    /// The answers of `together`, by the set in order.
    known: HashMap<Vec<usize>, bool>,
}

fn sorted(set: &[usize]) -> Vec<usize> {
    let mut sorted = set.to_vec();
    sorted.sort_unstable();
    sorted
}

/// Whether the results of `together_jobs` prove the set: the first run matches and no other does. The others prove that
/// each stand-in is taken only by a place that writes its word, never by a wildcard such as `[^a]+`.
fn proves(results: &[bool]) -> bool {
    results
        .split_first()
        .is_some_and(|(all, without)| *all && !without.contains(&true))
}

impl Naming<'_> {
    fn places_of(&self, arg: usize) -> &[Place] {
        let word = self.args.get(arg).map_or("", String::as_str);
        self.places.get(word).map_or(&[], Vec::as_slice)
    }

    /// The alternative in which each place that writes the word of a member may also take the stand-ins of the members
    /// with that word: `(?:STAND-INS|PLACE)`. A place inside a longer one is left out; None when two places cross.
    fn with_stand_ins(&self, members: &[usize]) -> Option<Vec<u16>> {
        struct Swap {
            at: usize,
            end: usize,
            text: Vec<u16>,
        }
        let mut words: Vec<(&[Place], &str, String)> = Vec::new();
        for i in members {
            let word = self.args.get(*i)?.as_str();
            let stand_in = format!("\\n{i}\\n");
            match words.iter_mut().find(|(_, known, _)| *known == word) {
                Some((_, _, stand_ins)) => *stand_ins = format!("{stand_ins}|{stand_in}"),
                None => words.push((self.places_of(*i), word, stand_in)),
            }
        }
        let mut swaps: Vec<Swap> = Vec::new();
        for (places, _, stand_ins) in words {
            for (at, end) in places {
                let mut text = units(&format!("(?:{stand_ins}|"));
                text.extend(self.source.get(*at..*end)?);
                text.push(u16::from(b')'));
                swaps.push(Swap {
                    at: *at,
                    end: *end,
                    text,
                });
            }
        }
        swaps.sort_by(|x, y| x.at.cmp(&y.at).then(y.end.cmp(&x.end)));
        let mut out = Vec::new();
        let mut from = 0;
        for swap in swaps {
            if from > 0 && swap.end <= from {
                continue;
            }
            if swap.at < from {
                return None;
            }
            out.extend(self.source.get(from..swap.at)?);
            out.extend(swap.text);
            from = swap.end;
        }
        out.extend(self.source.get(from..)?);
        Some(out)
    }

    /// The runs for a set: the alternative with all its stand-ins, then without those of each member in turn, all on the
    /// command with the stand-ins. None when two places cross.
    fn together_jobs(&self, set: &[usize]) -> Option<Vec<Job>> {
        let text = stand_in_text(self.args, set);
        let without = set.iter().map(|j| {
            let others: Vec<usize> = set.iter().copied().filter(|i| i != j).collect();
            self.with_stand_ins(&others)
        });
        std::iter::once(self.with_stand_ins(set))
            .chain(without)
            .map(|pattern| Some((pattern?, text.clone())))
            .collect()
    }

    /// Whether one way of matching the alternative writes all arguments of the set.
    fn together(&mut self, set: &[usize]) -> bool {
        let key = sorted(set);
        if let Some(known) = self.known.get(&key) {
            return *known;
        }
        let results = self
            .together_jobs(set)
            .and_then(|jobs| naming_batch(&jobs, self.budget));
        let proved = results.is_some_and(|results| proves(&results));
        self.known.insert(key, proved);
        proved
    }

    /// Of the candidates, the arguments that one way of matching names alone, all in one batch.
    fn singles(&self, candidates: &[usize]) -> Vec<usize> {
        let mut tried = Vec::new();
        let mut jobs = Vec::new();
        for i in candidates {
            if let Some(own) = self.together_jobs(&[*i]) {
                tried.push(*i);
                jobs.extend(own);
            }
        }
        if tried.is_empty() {
            return tried;
        }
        let results = naming_batch(&jobs, self.budget).unwrap_or_default();
        let proved = tried
            .iter()
            .zip(results.chunks(2))
            .filter(|(_, results)| proves(results));
        proved.map(|(i, _)| *i).collect()
    }
}

/// The ways of naming of one alternative that matches the command: the sets of arguments that one way of matching it
/// writes. The arguments it names alone, then all of them together; only when that fails, for each in order, the others
/// in order that `together` allows with it.
fn alternative_ways(args: &[String], source: &[u16], budget: &RefCell<NamingBudget>) -> Vec<Vec<usize>> {
    let spans = Spans::of(source);
    let mut places = HashMap::new();
    for word in args {
        if !places.contains_key(word.as_str()) {
            let count = &mut budget.borrow_mut().count;
            places.insert(word.as_str(), word_places(word, source, &spans, Some(count)));
        }
    }
    let mut naming = Naming {
        args,
        source,
        places,
        budget,
        known: HashMap::new(),
    };
    let candidates: Vec<usize> = (0..args.len()).filter(|i| !naming.places_of(*i).is_empty()).collect();
    let single = naming.singles(&candidates);
    if single.len() <= 1 || naming.together(&single) {
        return vec![single];
    }
    let mut sets: Vec<Vec<usize>> = Vec::new();
    for i in &single {
        let mut set = vec![*i];
        for j in &single {
            if j != i {
                set.push(*j);
                if !naming.together(&set) {
                    set.pop();
                }
            }
        }
        if !sets.iter().any(|known| sorted(known) == sorted(&set)) {
            sets.push(set);
        }
    }
    sets
}

/// The ways of naming of a regex rule that matches the command. The pattern is split at its `|` outside every group, and
/// each alternative is named as a pattern of its own: a match of the pattern is a match of one of them. The ways are
/// those of the alternatives that match, in their order, without one that another way holds entirely, at most MAX_WAYS.
/// One way that names nothing for a pattern whose match depends on the text around a place, and for a command with a line
/// break in an argument.
///
/// Each step is counted before it runs. When one does not fit in what is left, this rule names nothing and is noted as
/// too long; what it spent stays spent. When the time guard runs out, this rule and every later one of the decision name
/// nothing, and the rule is noted as slow.
fn regex_ways(args: &[String], rule: &str) -> Vec<Vector> {
    let none = || vec![vec![false; args.len()]];
    let source = units(regex_source(rule));
    let spans = Spans::of(&source);
    if spans.contextual || args.iter().any(|arg| arg.contains('\n')) {
        return none();
    }
    let shared = DECIDING.with_borrow(|deciding| deciding.as_ref().and_then(|deciding| deciding.budget.clone()));
    let budget = shared.unwrap_or_else(NamingBudget::new);
    budget.borrow_mut().count.out = false;
    let alternatives = alternatives_of(&source, &spans);
    let text = Rc::new(units(&args.join(" ")));
    let jobs: Vec<Job> = alternatives.iter().map(|one| (one.clone(), text.clone())).collect();
    let already_slow = budget.borrow().slow;
    let matched = if already_slow {
        None
    } else {
        naming_batch(&jobs, &budget)
    };
    let mut vectors: Vec<Vector> = Vec::new();
    for (alternative, matched) in alternatives.iter().zip(matched.unwrap_or_default()) {
        if budget.borrow().count.out || budget.borrow().slow {
            break;
        }
        if !matched {
            continue;
        }
        for set in alternative_ways(args, alternative, &budget) {
            let vector: Vector = (0..args.len()).map(|i| set.contains(&i)).collect();
            if !vectors.contains(&vector) {
                vectors.push(vector);
            }
        }
    }
    let (out, slow) = (budget.borrow().count.out, budget.borrow().slow);
    if slow {
        note(|deciding| {
            deciding.slow.push(Slow {
                rule: rule.to_owned(),
                naming: true,
            });
        });
    } else if out {
        note(|deciding| deciding.long.push(rule.to_owned()));
    }
    if slow || out {
        return none();
    }
    let held = |small: &Vector, big: &Vector| small != big && small.iter().zip(big).all(|(s, b)| !s || *b);
    let whole = vectors
        .iter()
        .filter(|vector| !vectors.iter().any(|other| held(vector, other)));
    whole.take(MAX_WAYS).cloned().collect()
}

/// The ways of naming of a rule against the command, or None when the rule does not match. A word rule has one way: the
/// arguments that its literal words matched. During a decision the ways of a rule and a command are kept.
fn naming_ways(args: &[String], rule: &str) -> Option<Vec<Vector>> {
    if !is_regex_rule(rule) {
        let found = match_words(args, &rule_tokens(rule))?;
        return Some(vec![(0..args.len()).map(|i| found.literal.contains(&i)).collect()]);
    }
    let key = (rule.to_owned(), args.to_vec());
    let kept = DECIDING.with_borrow(|deciding| deciding.as_ref().and_then(|deciding| deciding.memo.get(&key).cloned()));
    if kept.is_some() {
        return kept;
    }
    if !matches_regex(args, rule) {
        return None;
    }
    let ways = regex_ways(args, rule);
    note(|deciding| {
        deciding.memo.insert(key, ways.clone());
    });
    Some(ways)
}

/// None when the rule does not match the arguments, or has no such way of naming them; else for each argument whether way
/// number `way` names it. A word rule names what its literal words matched, in way 0. A regex rule names an argument only
/// when the pattern cannot match without the place that writes it, and the arguments of one way are written by one way of
/// matching the pattern.
pub fn match_named(args: &[String], rule: &str, way: usize) -> Option<Vector> {
    naming_ways(args, rule)?.get(way).cloned()
}

/// The places [start, end) of the groups of a match of the pattern, from start to end, on the text; None for a group
/// that took no part. None when it does not match, does not compile or runs out of time. Run only after a decision, on
/// the rule that made it: it never decides anything.
pub fn group_places(source: &str, text: &str) -> Option<Vec<Option<(usize, usize)>>> {
    let pattern = Pattern::whole(&units(source)).ok()?;
    match pattern.find_within(&units(text), super::GROUPS_TIME) {
        Found::Yes(found) => Some(
            found
                .groups()
                .skip(1)
                .map(|place| place.map(|p| (p.start, p.end)))
                .collect(),
        ),
        Found::No | Found::TooSlow => None,
    }
}

/// The length of the arguments joined by spaces, in the units that MAX_REGEX_INPUT counts.
pub(crate) fn joined_length(args: &[String]) -> usize {
    args.iter().map(|arg| js::len(arg)).sum::<usize>() + args.len().saturating_sub(1)
}

#[cfg(test)]
pub(super) fn next_batch_is_late(by: Duration) {
    LATE.set(by);
}
