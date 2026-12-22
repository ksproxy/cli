//! The regular expressions of rules: the engine in rust/vendor/regress, which answers as `RegExp` of Node 26, with a
//! limit of time. A fault of the engine ends the match and not ksproxy: a pattern that makes it panic counts as one that
//! does not compile, or as one that is too slow.

use super::pattern::units;
use regress::{Flags, Match, Regex};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

/// The most groups inside each other in a pattern of the owner. The engine takes a few more, for those that ksproxy puts
/// around it: `^(?:...)$`, the `(?s:...)` of a block rule, and the stand-ins of the naming.
pub(super) const MOST_GROUPS: u32 = 250;
const MOST_GROUPS_INSIDE: u32 = 255;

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
        match catch_unwind(AssertUnwindSafe(|| self.0.find_ucs2_within(text, until))) {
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

/// `compile_rule` for a rule that was checked when the inventory was read, with the groups that ksproxy puts around it.
pub(super) fn compile_checked(source: &str) -> Result<Pattern, String> {
    compile_rule(source, MOST_GROUPS_INSIDE - 1)
}

/// Whether a match of the pattern can be tried.
pub(crate) fn can_be_tried(source: &str) -> bool {
    compile_checked(source).is_ok()
}

/// Whether the pattern compiles alone.
pub(crate) fn compiles(source: &str) -> bool {
    Pattern::read(&units(source), MOST_GROUPS_INSIDE).is_ok()
}

/// A piece of a pattern that matches one unit: a character, an escape or a class.
pub(super) struct Piece(Regex);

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
        catch_unwind(AssertUnwindSafe(read)).ok()?.ok().map(Piece)
    }

    pub fn matches(&self, unit: u16) -> bool {
        catch_unwind(AssertUnwindSafe(|| self.0.find_from_ucs2(&[unit], 0).next().is_some())).unwrap_or(true)
    }
}
