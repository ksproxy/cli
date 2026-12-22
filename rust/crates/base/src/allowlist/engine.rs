//! The regular expressions of rules: the engine in rust/vendor/regress, which answers as `RegExp` of Node 26, with a
//! limit of time. A fault of the engine ends the match and not ksproxy: a pattern that makes it panic counts as one that
//! does not compile, or as one that is too slow. Nothing else in ksproxy uses the engine: its other searches have no limit.

use super::kept::Kept;
use super::pattern::units;
use regress::{Flags, Match, Regex};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The most groups inside each other in a pattern of the owner. The engine takes a few more, for those that ksproxy puts
/// around it: `^(?:...)$`, the `(?s:...)` of a block rule, and the stand-ins of the naming.
pub(super) const MOST_GROUPS: u32 = 250;
const MOST_GROUPS_INSIDE: u32 = 255;
/// The most rules that are kept compiled, and the most bytes of their text together.
const MAX_KEPT_RULES: usize = 256;
const MAX_KEPT_BYTES: usize = 1_000_000;

/// What a match gave.
#[derive(Debug)]
pub(super) enum Found {
    No,
    Yes(Match),
    TooSlow,
}

pub(super) struct Pattern(Regex);

impl Pattern {
    /// The pattern alone; the words of its mistake when it does not compile.
    pub fn read(source: &[u16], most_groups: u32) -> Result<Pattern, String> {
        match catch_unwind(AssertUnwindSafe(|| Regex::from_ucs2(source, most_groups))) {
            Ok(Ok(regex)) => Ok(Pattern(regex)),
            Ok(Err(mistake)) => Err(mistake.text),
            Err(_) => Err("the pattern cannot be read".to_owned()),
        }
    }

    /// `^(?:source)$`, which matches a text from start to end.
    pub fn whole(source: &[u16]) -> Result<Pattern, String> {
        let mut whole = units("^(?:");
        whole.extend(source);
        whole.extend(units(")$"));
        Pattern::read(&whole, MOST_GROUPS_INSIDE)
    }

    pub fn find(&self, text: &[u16], until: Instant) -> Found {
        let search = || {
            #[cfg(test)]
            faults::panic_if_faulty();
            self.0.find_ucs2_within(text, until)
        };
        match catch_unwind(AssertUnwindSafe(search)) {
            Ok(Ok(None)) => Found::No,
            Ok(Ok(Some(found))) => Found::Yes(found),
            Ok(Err(_)) | Err(_) => Found::TooSlow,
        }
    }

    pub fn find_within(&self, text: &[u16], limit: Duration) -> Found {
        self.find(text, Instant::now() + limit)
    }
}

/// The pattern of a rule, which matches from start to end. It must compile on its own as well, so that it cannot close
/// the group it is put in.
pub(super) fn compile_rule(source: &str, most_groups: u32) -> Result<Pattern, String> {
    let source_units = units(source);
    Pattern::read(&source_units, most_groups)
        .map_err(|words| format!("Invalid regular expression: /{source}/: {words}"))?;
    Pattern::whole(&source_units).map_err(|words| format!("Invalid regular expression: /^(?:{source})$/: {words}"))
}

thread_local! {
    /// None for a source that does not compile.
    static COMPILED: RefCell<Kept<String, Option<Rc<Pattern>>>> =
        RefCell::new(Kept::new(MAX_KEPT_RULES, MAX_KEPT_BYTES));
}

/// `compile_rule` for a rule that was checked when the inventory was read, with the groups that ksproxy puts around it:
/// None when it does not compile. The last rules are kept, since every call asks for them again.
pub(super) fn compile_checked(source: &str) -> Option<Rc<Pattern>> {
    if let Some(pattern) = COMPILED.with_borrow(|kept| kept.get(source)) {
        return pattern;
    }
    let pattern = compile_rule(source, MOST_GROUPS_INSIDE - 1).ok().map(Rc::new);
    COMPILED.with_borrow_mut(|kept| kept.keep(source.to_owned(), source.len(), pattern.clone()));
    pattern
}

/// Whether a match of the pattern can be tried.
pub(crate) fn can_be_tried(source: &str) -> bool {
    compile_checked(source).is_some()
}

/// Whether the pattern compiles alone.
pub(crate) fn compiles(source: &str) -> bool {
    Pattern::read(&units(source), MOST_GROUPS_INSIDE).is_ok()
}

/// A piece of a pattern that matches one unit: a character, an escape or a class.
pub(super) struct Piece(Pattern);

impl Piece {
    /// None when the text is no pattern alone.
    pub fn read(text: &[u16], ignore_case: bool) -> Option<Piece> {
        let flags = Flags {
            icase: ignore_case,
            ..Flags::default()
        };
        let mut whole = units("^(?:");
        whole.extend(text);
        whole.extend(units(")$"));
        let read = || Regex::from_unicode(whole.iter().copied().map(u32::from), flags);
        catch_unwind(AssertUnwindSafe(read))
            .ok()?
            .ok()
            .map(|regex| Piece(Pattern(regex)))
    }

    /// Also yes when it is not known: a piece that matches more makes more ways, and then less is named.
    pub fn matches(&self, unit: u16) -> bool {
        !matches!(self.0.find_within(&[unit], super::MATCH_TIME), Found::No)
    }
}

#[cfg(test)]
pub(crate) mod faults {
    use std::cell::Cell;

    thread_local! {
        static FAULTY: Cell<bool> = const { Cell::new(false) };
    }

    /// Runs work with an engine that panics at each search.
    pub fn with_a_faulty_engine<T>(work: impl FnOnce() -> T) -> T {
        FAULTY.set(true);
        let result = work();
        FAULTY.set(false);
        result
    }

    /// As a panic, without its message on the screen.
    pub fn panic_if_faulty() {
        if FAULTY.get() {
            std::panic::resume_unwind(Box::new("a fault of the engine"));
        }
    }
}
