//! A regex(...) rule as src/allowlist.js reads it: the pattern alone must compile, and ^(?:pattern)$ is what runs.
use regress::{Flags, Regex};

pub const NO: u32 = 0;
pub const SLOW: u32 = 1;
pub const SKIPPED: u32 = 2;
/// The pattern does not compile.
pub const NONE: u32 = 3;
/// From here on: a match, and a hash of the places of its groups.
pub const MATCH: u32 = 16;

pub struct Rule(Regex);

/// The pattern goes in as UTF-16 units, one "character" each, as Node reads a pattern without the flag u.
fn compile(units: impl Iterator<Item = u16> + Clone) -> Result<Regex, String> {
    Regex::from_unicode(units.map(u32::from), Flags::default()).map_err(|e| e.text)
}

impl Rule {
    pub fn read(source: &[u16]) -> Result<Rule, String> {
        compile(source.iter().copied())?;
        let whole = "^(?:"
            .encode_utf16()
            .chain(source.iter().copied())
            .chain(")$".encode_utf16());
        compile(whole).map(Rule)
    }
    #[cfg(feature = "steps")]
    pub fn within(
        &self,
        text: &[u16],
        steps: u64,
        until: Option<std::time::Instant>,
    ) -> Result<Option<regress::Match>, ()> {
        self.0.find_ucs2_within(text, steps, until)
    }
    pub fn groups(&self, text: &[u16]) -> Option<Vec<Option<std::ops::Range<usize>>>> {
        self.0
            .find_from_ucs2(text, 0)
            .next()
            .map(|m| m.groups().collect())
    }
}

fn hash(values: impl Iterator<Item = u32>) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for value in values {
        hash = (hash ^ value).wrapping_mul(0x0100_0193);
        hash ^= hash >> 15;
    }
    hash
}

pub fn matched(places: impl Iterator<Item = u32>) -> u32 {
    hash(places) | MATCH
}

pub fn answer(rule: Result<&Rule, &String>, text: &[u16]) -> u32 {
    let Ok(rule) = rule else { return NONE };
    match rule.groups(text) {
        None => NO,
        Some(groups) => {
            let places = groups
                .into_iter()
                .flat_map(|g| g.map_or([u32::MAX, u32::MAX], |r| [r.start as u32, r.end as u32]));
            matched(places)
        }
    }
}

/// A hash of the places of all matches of a pattern in a text.
pub fn found(source: &[u16], text: &[u16]) -> u32 {
    let one = compile(source.iter().copied()).unwrap();
    hash(one.find_from_ucs2(text, 0).map(|m| m.start() as u32))
}
