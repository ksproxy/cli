//! src/start-screen/state.js: what the screen knows and what its keys do to it: the targets of the table, the rows of
//! the log, the selection, the search and the boxes. Pure: no terminal and no timer; `view` draws it. Every text that
//! comes in from a target, a server or the agent is cleaned here before it is kept.

use std::collections::VecDeque;

use ksp_base::text::sanitize_for_terminal;
use ksp_base::{Object, js};
use ksp_start::table::ChosenName;
use ksp_wire::log_format::id_of;
use serde_json::{Value, json};

pub const KEPT_ROWS: usize = 5000;
pub const OPENING: &str = "OPENING";

/// A target of the table.
#[derive(Debug, Clone, Default)]
pub struct Target {
    pub project: Option<String>,
    pub name: String,
    pub kind: String,
    pub description: String,
    /// None until a line of the log tells it.
    pub status: Option<&'static str>,
    pub text: String,
    pub count: String,
    pub reason: String,
    // The name as start gave it: with the project it is the key of the target.
    pub(crate) key: String,
}

/// The status that start wrote in colour in a row: where it stands in the text, its length and its colour code, in
/// UTF-16 units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paint {
    pub at: usize,
    pub len: usize,
    pub code: String,
}

/// The id of the line between the earlier rows and the rows of this run: no count of `start` reaches it.
pub const MARKER_ID: u64 = u64::MAX;

/// The id of the earlier row at this place.
pub fn earlier_id(at: usize) -> u64 {
    MARKER_ID - 1 - at as u64
}

/// A row of the log.
#[derive(Debug, Clone, Default)]
pub struct Row {
    pub id: u64,
    pub text: String,
    pub entry: Option<Object>,
    pub said: Option<Object>,
    pub project: Option<String>,
    pub paint: Option<Paint>,
    /// The line between the earlier rows and the rows of this run: `view` fills it to the width.
    pub marker: bool,
    /// An earlier row of the key h: its box says its date.
    pub earlier: bool,
}

// What the key h put above the rows, with what the selection and the window were before.
struct History {
    rows: Vec<Row>,
    marker: Row,
    sel: Option<u64>,
    follow: bool,
    top: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    Log,
    Table,
}

/// What a `y` does at a question of yes or no.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirm {
    Quit,
    /// Reconnects this target of the table.
    Reconnect(usize),
}

/// What a box shows: a row of the log by its id, or a target of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxOf {
    Row(u64),
    Target(usize),
    /// The box of the key a.
    Connect,
}

/// The one thing that takes the keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// The line of `/`: a text to search, or the id of a row to go to.
    Search {
        /// The characters of an id typed after a # that came first, else None: the line is a text search.
        id: Option<String>,
        bottom: String,
        /// Said behind the empty line.
        hint: Option<&'static str>,
    },
    Confirm {
        bottom: String,
        yes: Confirm,
    },
    Box {
        of: BoxOf,
        scroll: usize,
        /// The words for the keys of the box, as the keys bar says them; None until it was drawn once.
        keys: Option<String>,
    },
    /// A hidden question; the controller keeps what was typed, under this number.
    Prompt {
        bottom: String,
        number: u64,
    },
}

impl Mode {
    /// The text of the bottom line while this mode holds it.
    pub fn bottom(&self) -> Option<&str> {
        match self {
            Mode::Search { bottom, .. } | Mode::Confirm { bottom, .. } | Mode::Prompt { bottom, .. } => Some(bottom),
            Mode::Box { .. } => None,
        }
    }

    /// What stands behind the bottom line, dim.
    pub fn hint(&self) -> Option<&'static str> {
        match self {
            Mode::Search { hint, .. } => *hint,
            _ => None,
        }
    }
}

pub struct State {
    /// What the header says of the projects.
    pub label: String,
    /// Whether the statuses and the keys of the keys bar are in colour (no NO_COLOR, no TERM=dumb).
    pub color: bool,
    pub targets: Vec<Target>,
    pub rows: VecDeque<Row>,
    history: Option<History>,
    // True for one window after h: the marker line goes to the middle of it.
    center: bool,
    pub focus: Focus,
    pub table_sel: usize,
    /// The id of the selected row of the log; None follows the newest one.
    pub sel: Option<u64>,
    pub top: usize,
    pub follow: bool,
    pub fresh: usize,
    pub hide_table: bool,
    /// The text searched for; empty is no search.
    pub search: String,
    pub mode: Option<Mode>,
    /// A line for the bottom bar, until the next key.
    pub note: String,
    /// `canSecret`: whether the keys bar of the table offers `s`.
    pub can_secret: Option<fn(&State) -> bool>,
}

// A text from a target, a server or the agent, safe on the terminal.
fn clean(text: &str) -> String {
    sanitize_for_terminal(text)
}

// The key of a target: its project (None for the default) and its name.
fn key_of(project: Option<&str>, name: &str) -> String {
    js::stringify(&json!([project, name]))
}

// The status that an entry of this event gives.
fn status_of(event: &str) -> Option<&'static str> {
    Some(match event {
        "target_opening" | "target_reconnect" => OPENING,
        "target_up" | "target_recovered" => "UP",
        "target_skipped" => "SKIPPED",
        "target_down" => "DOWN",
        _ => return None,
    })
}

/// The targets with this status: what the header and the line under the list count.
pub fn count_status(targets: &[Target], status: &str) -> usize {
    targets.iter().filter(|target| target.status == Some(status)).count()
}

/// The counts of the header, such as "4 targets: 3 up, 1 down".
pub fn summary_of(targets: &[Target]) -> String {
    let words = [
        ("UP", "up"),
        ("DOWN", "down"),
        ("SKIPPED", "skipped"),
        ("WARN", "with a warning"),
        (OPENING, "opening"),
    ];
    let parts: Vec<String> = words
        .iter()
        .filter_map(|&(status, word)| {
            let number = count_status(targets, status);
            (number > 0).then(|| format!("{number} {word}"))
        })
        .collect();
    let plural = if targets.len() == 1 { "" } else { "s" };
    let total = format!("{} target{plural}", targets.len());
    if parts.is_empty() {
        total
    } else {
        format!("{total}: {}", parts.join(", "))
    }
}

impl State {
    pub fn new(label: &str, color: bool) -> State {
        State {
            label: label.to_owned(),
            color,
            targets: Vec::new(),
            rows: VecDeque::new(),
            history: None,
            center: false,
            focus: Focus::Log,
            table_sel: 0,
            sel: None,
            top: 0,
            follow: true,
            fresh: 0,
            hide_table: false,
            search: String::new(),
            mode: None,
            note: String::new(),
            can_secret: None,
        }
    }

    fn shows(&self, row: &Row, needle: &str) -> bool {
        needle.is_empty() || js::lower(&row.text).contains(needle)
    }

    // How many rows stand above those of this run: the earlier ones and the marker.
    fn above(&self) -> usize {
        self.history.as_ref().map_or(0, |history| history.rows.len() + 1)
    }

    /// The row at this place of the list: the earlier rows, the marker line, then the rows of this run.
    pub fn row_at(&self, at: usize) -> Option<&Row> {
        match &self.history {
            Some(history) if at < history.rows.len() => history.rows.get(at),
            Some(history) if at == history.rows.len() => Some(&history.marker),
            _ => self.rows.get(at - self.above()),
        }
    }

    /// The places in the list (see `row_at`) of the rows that the log shows now: all, or those that hold the text
    /// searched for, in any case, over the whole row. The marker line shows in a search too.
    pub fn visible(&self) -> Vec<usize> {
        let needle = js::lower(&self.search);
        (0..self.above() + self.rows.len())
            .filter(|&at| {
                self.row_at(at)
                    .is_some_and(|row| row.marker || self.shows(row, &needle))
            })
            .collect()
    }

    // The place of the selected row in the shown rows; the last one when nothing, or a row that is gone, is selected.
    fn place_of_sel(&self, list: &[usize]) -> Option<usize> {
        let found = self.sel.and_then(|sel| {
            list.iter()
                .position(|&at| self.row_at(at).is_some_and(|row| row.id == sel))
        });
        found.or_else(|| list.len().checked_sub(1))
    }

    fn id_at(&self, list: &[usize], place: usize) -> Option<u64> {
        list.get(place).and_then(|&at| self.row_at(at)).map(|row| row.id)
    }

    /// The targets that start chose: each key once.
    pub fn set_targets(&mut self, chosen: &[ChosenName]) {
        for item in chosen {
            let key = key_of(item.project.as_deref(), &item.target);
            if self.targets.iter().any(|target| target.key == key) {
                continue;
            }
            self.targets.push(Target {
                key,
                project: item.project.clone(),
                name: clean(&item.target),
                kind: clean(&item.kind),
                description: clean(item.description.as_deref().unwrap_or_default()),
                ..Target::default()
            });
        }
    }

    /// What an entry of a target says to the table: the status, and the texts of the last column.
    pub fn apply_entry(&mut self, entry: &Object, project: Option<&str>) {
        let Some(name) = entry.get("target").and_then(Value::as_str) else {
            return;
        };
        let Some(event) = entry.get("event") else {
            return;
        };
        let event = event.as_str().unwrap_or_default();
        let status = status_of(event);
        let warns = event == "target_warn" || event == "target_review";
        let key = key_of(project, name);
        if !self.targets.iter().any(|target| target.key == key) {
            if status.is_none() && !warns {
                return;
            }
            let kind = entry.get("kind").filter(|kind| !kind.is_null());
            self.set_targets(&[ChosenName {
                project: project.map(str::to_owned),
                target: name.to_owned(),
                kind: kind.map(js::to_text).unwrap_or_default(),
                description: None,
            }]);
        }
        let Some(target) = self.targets.iter_mut().find(|target| target.key == key) else {
            return;
        };
        let message = entry.get("message").filter(|message| !message.is_null());
        let message = clean(&message.map(js::to_text).unwrap_or_default());
        if let Some(status) = status {
            target.status = Some(status);
            match event {
                "target_up" | "target_recovered" => {
                    if let Some(count) = entry.get("count").and_then(Value::as_str) {
                        target.count = clean(count);
                    }
                    target.text.clear();
                    target.reason.clear();
                }
                "target_opening" | "target_reconnect" => target.text.clear(),
                _ => {
                    if event == "target_skipped" {
                        target.text.clone_from(&message);
                    }
                    target.reason = message;
                }
            }
        } else if warns && (target.status.is_none() || target.status == Some(OPENING)) {
            // A WARN or a REVIEW line stands only for a target that has no word beyond opening yet.
            if event == "target_warn" {
                target.status = Some("WARN");
            }
            target.text = message;
        }
    }

    /// A row of the log. A row that is kept already (its id) is changed in place.
    pub fn add_row(&mut self, mut row: Row) {
        row.text = clean(&row.text.replace('\n', " "));
        if let Some(kept) = self.rows.iter_mut().find(|kept| kept.id == row.id) {
            *kept = row;
            return;
        }
        let counts = !self.follow && self.shows(&row, &js::lower(&self.search));
        self.rows.push_back(row);
        if self.rows.len() > KEPT_ROWS {
            self.rows.pop_front();
        }
        if counts {
            self.fresh += 1;
        }
    }

    pub fn row_of(&self, id: u64) -> Option<&Row> {
        (0..self.above() + self.rows.len())
            .filter_map(|at| self.row_at(at))
            .find(|row| row.id == id)
    }

    /// Whether the earlier rows of the key h show.
    pub fn shows_history(&self) -> bool {
        self.history.is_some()
    }

    /// Puts earlier rows above the rows, apart from them, so that they push none of this run out; the selection goes to
    /// the marker line between the two.
    pub fn show_history(&mut self, mut rows: Vec<Row>) {
        for row in &mut rows {
            row.text = clean(&row.text.replace('\n', " "));
        }
        let marker = Row {
            id: MARKER_ID,
            text: " ── earlier runs above · this run below ".to_owned(),
            marker: true,
            ..Row::default()
        };
        self.history = Some(History {
            rows,
            marker,
            sel: self.sel,
            follow: self.follow,
            top: self.top,
        });
        self.sel = Some(MARKER_ID);
        self.follow = false;
        self.center = true;
    }

    /// Takes them away. A selection on one of them, or on the marker, goes back to what it was before, with the window;
    /// any other stays where it is in the window, which loses the rows that went.
    pub fn hide_history(&mut self) {
        let shown = self.visible().len();
        let Some(history) = self.history.take() else {
            return;
        };
        self.center = false;
        let sel = self.sel;
        if sel != Some(MARKER_ID) && !history.rows.iter().any(|row| Some(row.id) == sel) {
            self.top = self.top.saturating_sub(shown.saturating_sub(self.visible().len()));
            return;
        }
        self.top = history.top;
        self.sel = history.sel;
        self.follow = history.follow;
        if history.follow {
            self.fresh = 0;
        }
    }

    /// Follow on: the selection goes to the newest row. Off: the view stays where it is.
    pub fn set_follow(&mut self, on: bool) {
        self.follow = on;
        if on {
            self.sel = None;
            self.fresh = 0;
        } else if self.sel.is_none() {
            let list = self.visible();
            self.sel = list.len().checked_sub(1).and_then(|last| self.id_at(&list, last));
        }
    }

    /// Moves the selection of the log by `delta` rows; going up pauses the following.
    pub fn move_log(&mut self, delta: i64) {
        let list = self.visible();
        let Some(place) = self.place_of_sel(&list) else {
            return;
        };
        let last = list.len().saturating_sub(1);
        let to = (place as i64).saturating_add(delta).clamp(0, last as i64) as usize;
        self.sel = self.id_at(&list, to);
        if delta < 0 {
            self.follow = false;
        }
        if to == last && self.follow {
            self.sel = None;
        }
    }

    pub fn move_table(&mut self, delta: i64) {
        let last = self.targets.len().saturating_sub(1) as i64;
        self.table_sel = (self.table_sel as i64).saturating_add(delta).clamp(0, last) as usize;
    }

    pub fn selected_row(&self) -> Option<&Row> {
        let list = self.visible();
        let at = list.get(self.place_of_sel(&list)?)?;
        self.row_at(*at)
    }

    pub fn selected_target(&self) -> Option<&Target> {
        self.targets.get(self.table_sel)
    }

    /// Selects the newest shown row whose id (the first characters of its callId) starts with these characters; false
    /// when none does.
    pub fn select_id_start(&mut self, start: &str) -> bool {
        let found = self.visible().into_iter().rev().find_map(|at| {
            let row = self.row_at(at)?;
            let id = id_of(row.entry.as_ref());
            (!id.is_empty() && id.starts_with(start)).then_some(row.id)
        });
        let Some(id) = found else {
            return false;
        };
        self.sel = Some(id);
        self.follow = false;
        true
    }

    /// The text of the divider under the log.
    pub fn divider_text(&self) -> String {
        if !self.search.is_empty() {
            // The marker line is no line to count.
            let marker = usize::from(self.history.is_some());
            let shown = self.visible().len() - marker;
            let all = self.above() + self.rows.len() - marker;
            return format!("search \"{}\": {shown} of {all} lines", self.search);
        }
        if self.follow {
            return "following".to_owned();
        }
        let plural = if self.fresh == 1 { "" } else { "s" };
        format!("paused, {} new line{plural}", self.fresh)
    }

    /// The window of `height` rows: the shown rows, the first one of the window and the selected one, as places in the
    /// shown rows. The window follows the end while following, else keeps the selection in view.
    pub fn window_for(&mut self, height: usize) -> (Vec<usize>, usize, Option<usize>) {
        let list = self.visible();
        let at = self.place_of_sel(&list);
        let last = list.len().saturating_sub(height);
        if self.center {
            self.top = at.unwrap_or(0).saturating_sub(height / 2).min(last);
            self.center = false;
        }
        if self.follow || self.sel.is_none() {
            self.top = last;
        } else {
            let place = at.unwrap_or(0);
            if place < self.top {
                self.top = place;
            }
            if place >= self.top + height {
                self.top = (place + 1).saturating_sub(height);
            }
            self.top = self.top.min(last);
        }
        (list, self.top, at)
    }

    pub fn focus_next(&mut self) {
        if self.hide_table {
            return;
        }
        self.focus = match self.focus {
            Focus::Log => Focus::Table,
            Focus::Table => Focus::Log,
        };
    }

    pub fn toggle_table(&mut self) {
        self.hide_table = !self.hide_table;
        if self.hide_table {
            self.focus = Focus::Log;
        }
    }
}

#[cfg(test)]
mod tests;
