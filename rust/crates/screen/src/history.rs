//! src/start-screen/history.js: the earlier rows that the key h of the screen of `start --interactive` puts above the
//! rows of this run: the lines of the log files of the projects that the screen runs, written as `ksproxy log` writes
//! them, in the columns of start with the date before the time. A log that is missing, empty or unreadable gives no row.

use ksp_base::audit::{PORT_CLOSE_EVENT, PORT_OPEN_EVENT};
use ksp_base::traits::Kinds;
use ksp_base::{Env, Object, js, paths, time};
use ksp_wire::log_format::{Format, LineOptions, LogPrinter, MAX_NAME, Named, PrinterOptions, RuleFinder};
use ksp_wire::log_read::{bare, is_call, last_rows};
use serde_json::Value;

/// The most earlier rows.
pub const HISTORY_ROWS: usize = 500;
// The screen cuts a row at its own width.
const WHOLE: u64 = 100_000;
// The events whose text ksproxy writes in one form, with counts or with the address that it listens on. Every other line
// of a target or of CLOSING can hold any text of a program or a server, so an earlier row shows none of it, except the UP
// row of an open, which keeps its description and count (with -v, and in its box).
const KEEPS_TEXT: [&str; 4] = ["session_start", "session_end", "session_exposed", "session_unexposed"];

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

// An entry as an earlier row shows it.
fn shown_entry(entry: &Object) -> Object {
    let mut shown = bare(entry);
    let event = shown.get("event").and_then(Value::as_str);
    let keeps = is_call(&shown) || event.is_some_and(|event| event == "call_start" || KEEPS_TEXT.contains(&event));
    if !keeps {
        shown.shift_remove("message");
    }
    shown
}

// `Date.parse(entry.ts)`: the date is read of the text of `ts`. None for no date, and where Node throws.
fn date_of(entry: &Object) -> Option<i64> {
    match entry.get("ts")? {
        // As it is: every line of the logs comes here.
        ts @ Value::String(_) => time::date_ms(ts),
        other => time::date_ms(&Value::String(js::try_to_text(other)?)),
    }
}

// Whether Node can make the box of the row, `rowBox`: it writes some values of a call that the line does not, and leaves
// the entry out where one has no text (an object with a key "toString").
fn has_box(entry: &Object) -> bool {
    let event = entry.get("event");
    if !is_call(entry) && event.is_none_or(|event| event != "call_start") {
        return true;
    }
    let writes = |value: Option<&Value>| value.is_none_or(|value| js::try_to_text(value).is_some());
    let exit = event.is_some_and(|event| event == "call_start") || writes(entry.get("exitCode"));
    let review = writes(entry.get("review").and_then(|review| review.get("reason")));
    let rule = entry.get("ruleAt").is_some_and(Value::is_string) || writes(entry.get("rule"));
    let refused = entry.get("decision").is_some_and(|decision| decision == "refused");
    exit && review && rule && (!refused || writes(entry.get("reason")))
}

/// The newest `HISTORY_ROWS` rows of all the projects, merged by time, oldest first (`earlierRows`). An entry whose line
/// or box cannot be made, such as one with a field of a wrong type, is left out.
pub fn earlier_rows(kinds: &Kinds, env: &Env, projects: &[Project], options: Options) -> Vec<Earlier> {
    let whole = LineOptions {
        width: Some(WHOLE),
        ..LineOptions::default()
    };
    let mut printers = Vec::new();
    // The time of each row, its entry and the place of its project.
    let mut found = Vec::new();
    for (place, project) in projects.iter().enumerate() {
        let printer = LogPrinter::new(
            kinds,
            PrinterOptions {
                format: Format::Dated,
                project: project.project.as_deref(),
                several: options.several,
                verbose: options.verbose,
                max_name: MAX_NAME,
                rule_text: Some(project.rule_text.clone()),
            },
        );
        let shows = |entry: &Object| {
            let event = entry.get("event").and_then(Value::as_str);
            if date_of(entry).is_none_or(|at| at >= options.before)
                || event.is_some_and(|event| event == PORT_OPEN_EVENT || event == PORT_CLOSE_EVENT)
            {
                return false;
            }
            let shown = shown_entry(entry);
            has_box(&shown) && printer.line(&shown, whole).is_some()
        };
        let env = paths::with_project(env, project.project.as_deref());
        let rows = last_rows(&env, HISTORY_ROWS, shows);
        found.extend(rows.iter().map(|entry| (date_of(entry), shown_entry(entry), place)));
        printers.push(printer);
    }
    // A sort that keeps the order of equal times: that of the projects, then that of the log.
    found.sort_by_key(|(at, _, _)| *at);
    found.drain(..found.len().saturating_sub(HISTORY_ROWS));
    let names: Vec<Named<'_>> = found
        .iter()
        .filter_map(|(_, entry, place)| {
            let project = projects.get(*place)?.project.as_deref();
            let target = entry.get("target")?.as_str()?;
            Some(Named::Target { project, target })
        })
        .collect();
    for printer in &mut printers {
        printer.set_names(names.iter().copied());
    }
    drop(names);
    let how = LineOptions {
        color: options.color,
        ..whole
    };
    found
        .into_iter()
        .filter_map(|(_, entry, place)| {
            let line = printers.get(place)?.line(&entry, how)?;
            let project = projects.get(place)?.project.clone();
            Some(Earlier { line, entry, project })
        })
        .collect()
}
