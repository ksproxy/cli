//! src/start-table.js: the table of the opening part: a header, one row for each line of a target while the targets
//! open, and a summary. `ksproxy portforward` prints the same.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ksp_base::audit::{self, FieldOptions, Fields, PORT_KIND};
use ksp_base::text::sanitize_for_terminal;
use ksp_base::traits::{Boxed, Kinds};
use ksp_base::{Object, js, paths};
use ksp_wire::log_format::{Piece, fit_name, places_of, render};
use serde_json::Value;
use tokio::sync::watch;

// Every status that a row can have, for the width of its column: it is known before the first target opens.
const STATUSES: [&str; 5] = ["OPENING", "UP", "WARN", "SKIPPED", "REVIEW"];
const MAX_NAME: usize = 40;
const MAX_DESCRIPTION: usize = 40;
const GAP: &str = "  ";

/// One chosen target or port, as `setNames` of the log printer and the table take it.
#[derive(Debug, Clone)]
pub struct ChosenName {
    pub project: Option<String>,
    pub target: String,
    /// The label of the kind.
    pub kind: String,
    pub description: Option<String>,
}

fn places_in(text: &str) -> usize {
    text.chars().map(places_of).sum()
}

// The text cut to `max` places with an ellipsis at its end, which takes one place; a text that fits stays whole.
fn cut_places(text: &str, max: usize) -> String {
    if places_in(text) <= max {
        return text.to_owned();
    }
    let mut kept = String::new();
    let mut places = 0;
    for sign in text.chars() {
        if places + places_of(sign) > max - 1 {
            break;
        }
        kept.push(sign);
        places += places_of(sign);
    }
    kept + "…"
}

fn pad_places(text: &str, width: usize) -> String {
    format!("{text}{}", " ".repeat(width.saturating_sub(places_in(text))))
}

// PROJECT/TARGET with several projects, the target alone with one.
fn name_of(project: Option<&str>, target: &str, several: bool) -> String {
    match several {
        true => format!("{}/{target}", project.unwrap_or(paths::PROJECT_DEFAULT)),
        false => target.to_owned(),
    }
}

/// `shownDescription`: cleaned for the terminal and cut; empty without one.
pub fn shown_description(description: Option<&str>) -> String {
    description.map_or_else(String::new, |text| {
        cut_places(&sanitize_for_terminal(text), MAX_DESCRIPTION)
    })
}

#[derive(Clone, Copy)]
struct Widths {
    kind: usize,
    status: usize,
    name: usize,
    description: usize,
    // False when no target has a description: the column is then left out.
    with_description: bool,
}

impl Widths {
    // Each column at least its header; the kind, the name and the description as long as the longest of the chosen
    // targets, the name and the description at most 40.
    fn of(targets: &[ChosenName], several: bool) -> Widths {
        let longest = |least: &str, texts: &mut dyn Iterator<Item = String>| {
            texts.fold(places_in(least), |most, text| most.max(places_in(&text)))
        };
        let descriptions: Vec<String> = targets
            .iter()
            .map(|item| shown_description(item.description.as_deref()))
            .collect();
        Widths {
            kind: longest(
                "KIND",
                &mut targets.iter().map(|item| sanitize_for_terminal(&item.kind)),
            ),
            status: longest("STATUS", &mut STATUSES.iter().map(|status| (*status).to_owned())),
            name: longest(
                "NAME",
                &mut targets
                    .iter()
                    .map(|item| name_of(item.project.as_deref(), &item.target, several)),
            )
            .min(MAX_NAME),
            description: longest("DESCRIPTION", &mut descriptions.iter().cloned()),
            with_description: descriptions.iter().any(|text| !text.is_empty()),
        }
    }

    // Each column padded and followed by the gap, the status marked so that it can be coloured, the last column never
    // padded.
    fn pieces(&self, [kind, status, name, description, last]: [&str; 5]) -> Vec<Piece> {
        let piece = |text: String, status: bool| Piece { text, status };
        let after_status = " ".repeat(self.status.saturating_sub(js::len(status))) + GAP;
        let mut pieces = vec![
            piece(pad_places(kind, self.kind) + GAP, false),
            piece(status.to_owned(), true),
            piece(after_status, false),
            piece(pad_places(name, self.name) + GAP, false),
        ];
        if self.with_description {
            pieces.push(piece(pad_places(description, self.description) + GAP, false));
        }
        pieces.push(piece(last.to_owned(), false));
        pieces
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Up,
    Warned,
    Skipped,
}

// The state of a target after one more row of it: UP makes it up and SKIPPED skipped, whatever came before; a WARN
// makes a target without a state warned, so that a target that opened with a warning in place of UP is counted, and a
// warning of a rule before UP or SKIPPED is not. OPENING and REVIEW change nothing.
fn state_of(event: Option<&str>, before: Option<State>) -> Option<State> {
    match event {
        Some("target_up") => Some(State::Up),
        Some("target_skipped") => Some(State::Skipped),
        Some("target_warn") => before.or(Some(State::Warned)),
        _ => before,
    }
}

// A target of a project, by the JSON text of its name, as the JavaScript keys it.
type Key = (Option<String>, String);

// N targets: U up, W with a warning, S skipped, each count left out when it is 0.
fn part_text(states: &HashMap<Key, State>, word: &str) -> Option<String> {
    let total = states.len();
    if total == 0 {
        return None;
    }
    let parts: Vec<String> = [
        (State::Up, "up"),
        (State::Warned, "with a warning"),
        (State::Skipped, "skipped"),
    ]
    .into_iter()
    .filter_map(|(wanted, text)| {
        let number = states.values().filter(|state| **state == wanted).count();
        (number > 0).then(|| format!("{number} {text}"))
    })
    .collect();
    let plural = if total == 1 { "" } else { "s" };
    Some(format!("{total} {word}{plural}: {}", parts.join(", ")))
}

struct Run {
    left: HashSet<Option<String>>,
    // What the summary counts: each target, and apart from them each port of the owner, that has a row. A name is used
    // once in a project, also among the ports.
    targets: HashMap<Key, State>,
    ports: HashMap<Key, State>,
    started: bool,
    ended: bool,
}

struct Table {
    widths: Widths,
    several: bool,
    // The label of the kind and the shown description of each chosen target, by the name of its column.
    chosen: HashMap<String, (String, String)>,
    run: Mutex<Run>,
    done: watch::Sender<bool>,
}

/// The part of the shared table of one session of `start_many` (`holdPart`): once the session is left out, its finish
/// counts only at `release`, and the summary of that goes to `write`.
pub(crate) struct Part {
    leaving: AtomicBool,
    released: watch::Sender<bool>,
    // The project of a finish that waits for the release.
    pending: Mutex<Option<Option<String>>>,
    write: Box<dyn Fn(&str) + Send + Sync>,
}

impl Part {
    pub(crate) fn new(write: Box<dyn Fn(&str) + Send + Sync>) -> Arc<Part> {
        Arc::new(Part {
            leaving: AtomicBool::new(false),
            released: watch::Sender::new(false),
            pending: Mutex::new(None),
            write,
        })
    }

    /// The session began to end with nothing open: it will be left out.
    pub(crate) fn leave(&self) {
        self.leaving.store(true, Ordering::SeqCst);
    }

    pub(crate) fn leaving(&self) -> bool {
        self.leaving.load(Ordering::SeqCst)
    }

    fn pending(&self) -> MutexGuard<'_, Option<Option<String>>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The table of one run; a clone is the same table.
#[derive(Clone)]
pub struct StartTable(Arc<Table>, Option<Arc<Part>>);

// The fields of a line, as `logFields`. The table has no list of kinds: the label of a row is that of its chosen target.
fn fields(entry: &Object, project: Option<&str>, several: bool, said: bool) -> Option<Fields> {
    let options = FieldOptions {
        project,
        several,
        said,
        ..FieldOptions::default()
    };
    audit::log_fields(&Kinds(Vec::new()), entry, options)
}

impl StartTable {
    pub fn new(targets: &[ChosenName], projects: &[Option<String>], several: bool) -> StartTable {
        let chosen = targets.iter().map(|item| {
            let name = name_of(item.project.as_deref(), &item.target, several);
            let about = shown_description(item.description.as_deref());
            (name, (sanitize_for_terminal(&item.kind), about))
        });
        let table = Arc::new(Table {
            widths: Widths::of(targets, several),
            several,
            chosen: chosen.collect(),
            run: Mutex::new(Run {
                left: projects.iter().cloned().collect(),
                targets: HashMap::new(),
                ports: HashMap::new(),
                started: false,
                ended: false,
            }),
            done: watch::Sender::new(false),
        });
        StartTable(table, None)
    }

    /// The same table as one session of `start_many` gets it.
    pub(crate) fn part(&self, part: Arc<Part>) -> StartTable {
        StartTable(self.0.clone(), Some(part))
    }

    fn run(&self) -> MutexGuard<'_, Run> {
        self.0.run.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// True from the header until the end.
    pub fn running(&self) -> bool {
        let run = self.run();
        run.started && !run.ended
    }

    /// The header the first time, else None.
    pub fn header(&self, width: Option<usize>) -> Option<String> {
        {
            let mut run = self.run();
            if run.started || run.ended {
                return None;
            }
            run.started = true;
        }
        let pieces = self
            .0
            .widths
            .pieces(["KIND", "STATUS", "NAME", "DESCRIPTION", "ALLOWED"]);
        Some(render(&pieces, width, false))
    }

    /// The row of a lifecycle entry of a target.
    pub fn row(&self, entry: &Object, project: Option<&str>, width: Option<usize>, color: bool) -> String {
        let event = entry.get("event").and_then(Value::as_str);
        let kind = entry.get("kind").and_then(Value::as_str);
        let key = (
            project.map(str::to_owned),
            entry.get("target").map_or_else(|| "null".into(), js::stringify),
        );
        {
            let mut run = self.run();
            let own = match kind {
                Some(PORT_KIND) => &mut run.ports,
                _ => &mut run.targets,
            };
            if let Some(state) = state_of(event, own.get(&key).copied()) {
                own.insert(key, state);
            }
        }
        let Some(got) = fields(entry, project, self.0.several, false) else {
            return String::new();
        };
        let chosen = self.0.chosen.get(&got.name);
        let label = match chosen {
            Some((label, _)) => label.clone(),
            None => kind.map_or_else(|| "--".into(), sanitize_for_terminal),
        };
        let name = fit_name(&got.name, &got.project, &got.target, self.0.widths.name);
        let described = matches!(event, Some("target_opening" | "target_up" | "target_skipped"));
        let description = chosen.filter(|_| described).map_or("", |(_, about)| about);
        let count;
        let last = match event {
            Some("target_up") => {
                let value = entry.get("count").filter(|value| !value.is_null());
                count = sanitize_for_terminal(&value.map(js::to_text).unwrap_or_default());
                &count
            }
            Some("target_opening") => "",
            _ => &got.command,
        };
        let pieces = self.0.widths.pieces([&label, &got.status, &name, description, last]);
        render(&pieces, width, color)
    }

    /// A line that a target says, while the table runs; cut at `width` when one is given.
    pub(crate) fn said(
        &self,
        kind: &str,
        target: &str,
        text: &str,
        project: Option<&str>,
        width: Option<usize>,
    ) -> String {
        let entry: Object = [("kind", kind), ("target", target), ("text", text)]
            .into_iter()
            .map(|(key, value)| (key.to_owned(), Value::from(value)))
            .collect();
        let Some(got) = fields(&entry, project, self.0.several, true) else {
            return String::new();
        };
        let name = fit_name(&got.name, &got.project, &got.target, self.0.widths.name);
        let widths = Widths {
            description: 0,
            with_description: false,
            ..self.0.widths
        };
        render(&widths.pieces([&got.kind, "", &name, "", &got.command]), width, false)
    }

    fn end(&self) {
        self.run().ended = true;
        self.0.done.send_replace(true);
    }

    /// Ends once every project finished, or the table was closed; the one that finishes last writes the summary.
    pub fn finish<'a>(&'a self, project: Option<&'a str>, write: &'a (dyn Fn(&str) + Send + Sync)) -> Boxed<'a, ()> {
        let Some(part) = self.1.as_ref().filter(|part| part.leaving()) else {
            return self.finish_now(project, write);
        };
        *part.pending() = Some(project.map(str::to_owned));
        let (mut released, mut done) = (part.released.subscribe(), self.0.done.subscribe());
        Box::pin(async move {
            // The senders live in `self`.
            let _ = released.wait_for(|released| *released).await;
            let _ = done.wait_for(|ended| *ended).await;
        })
    }

    /// The line that says the session of this part is left out was written: its finish counts now, also when nobody
    /// waits for it.
    pub(crate) fn release(&self) {
        let Some(part) = &self.1 else {
            return;
        };
        part.released.send_replace(true);
        let pending = part.pending().take();
        if let Some(project) = pending {
            drop(self.finish_now(project.as_deref(), &*part.write));
        }
    }

    fn finish_now<'a>(&'a self, project: Option<&'a str>, write: &(dyn Fn(&str) + Send + Sync)) -> Boxed<'a, ()> {
        // At the call, as in the JavaScript: a project has finished also when nobody waits to the end.
        let last = {
            let mut run = self.run();
            let last = !run.ended && run.left.remove(&project.map(str::to_owned)) && run.left.is_empty();
            last.then(|| {
                let open = run.targets.values().chain(run.ports.values());
                open.into_iter().any(|state| *state != State::Skipped).then(|| {
                    let parts = [part_text(&run.targets, "target"), part_text(&run.ports, "port")];
                    parts.into_iter().flatten().collect::<Vec<_>>().join("; ")
                })
            })
        };
        if let Some(summary) = last {
            if let Some(summary) = summary {
                write(&format!("\n{summary}\n\n"));
            }
            self.end();
        }
        let mut done = self.0.done.subscribe();
        Box::pin(async move {
            // The sender lives in `self`, so this ends only when the table did.
            let _ = done.wait_for(|ended| *ended).await;
        })
    }

    /// Ends the table without a summary and frees every wait.
    pub fn close(&self) {
        self.end();
    }
}

#[cfg(test)]
#[path = "table_tests.rs"]
mod tests;
