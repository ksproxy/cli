//! src/start-screen/history.js: the earlier rows that the key h of the screen of `start --interactive` puts above the
//! rows of this run.

use ksp_base::traits::Kinds;
use ksp_base::{Env, Object};
use ksp_wire::log_format::RuleFinder;

/// The most earlier rows.
pub const HISTORY_ROWS: usize = 500;

/// What `start` registered of one project.
pub struct Project {
    /// None is the default project.
    pub project: Option<String>,
    pub rule_text: RuleFinder,
}

/// One earlier row.
pub struct Earlier {
    /// The line with its colour codes, when colour was asked for.
    pub line: String,
    /// The entry as the row shows it.
    pub entry: Object,
    pub project: Option<String>,
}

/// What `earlier_rows` is asked for.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// When this start began, in milliseconds since 1970: only what is older is earlier.
    pub before: i64,
    pub several: bool,
    pub verbose: bool,
    pub color: bool,
}

/// The newest `HISTORY_ROWS` rows of all the projects, merged by time, oldest first (`earlierRows`).
// Port of 0.30.0: gives no row yet.
pub fn earlier_rows(_kinds: &Kinds, _env: &Env, _projects: &[Project], _options: Options) -> Vec<Earlier> {
    Vec::new()
}
