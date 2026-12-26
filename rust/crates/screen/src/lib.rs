//! The part `screen` of ksproxy: the full screen of `ksproxy start --interactive` (src/start-screen/).
//! See "Wave 2" of rust/INTERFACES.md.
//!
//! This file is the controller (src/start-screen/index.js): the screen opens once `start` is ready, takes every row that
//! `start` prints from then on, and gives the terminal back on every way out. Nothing the agent sends reaches a key or a
//! prompt: every text of a target, a server or the agent is cleaned before it is kept, and a row is only ever drawn
//! through `term::fit_row`.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, TryLockError, Weak};
use std::time::{Duration, Instant};

use ksp_base::opening_line::Exclusive;
use ksp_base::refs::not_set_name;
use ksp_base::text::sanitize_for_terminal;
use ksp_base::traits::{Boxed, Kinds, OwnerTerminal, Stop, Turn, Typed, stopped};
use ksp_base::{Env, Object, js};
use ksp_secrets::cleared::clear_value;
use ksp_secrets::terminal::{Console, Keys, cancel_scope, within_cancel_scope};
use ksp_start::input::Input;
use ksp_start::io::{Io, Stream};
use ksp_start::live::{Observe, RowInfo, Rows, Sink, Slot, Started, Which};
use ksp_start::screen_host::{Connect, ItemOf, Reconnect, Registered, Reply, ScreenHost};
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::table::ChosenName;
use ksp_web::fields::Item;
use ksp_wire::control::Message;
use ksp_wire::log_format::{ID_WIDTH, RuleFinder};
use serde_json::Value;
use tokio::runtime::RuntimeFlavor;
use tokio::sync::{Notify, OwnedMutexGuard, broadcast, oneshot, watch};

use crate::boxes::{Content, more_box, row_box, target_box};
use crate::connect::connect_lines;
use crate::keys::{Hidden, Key};
use crate::state::{BoxOf, Confirm, Focus, Mode, Paint, Row, State, Target, earlier_id};
use crate::term::{End, Phase, Term};
use crate::view::{
    BoxView, CONNECT_WIDTH, box_inner, box_keys, box_over, box_room, box_scroll, fit, list_size, popup_width,
    screen_lines, without_colour, wrap_text,
};

pub mod boxes;
pub mod connect;
pub mod history;
pub mod install_icons;
pub mod keys;
#[cfg(test)]
#[path = "../tests/beside/node.rs"]
mod node_beside;
pub mod places;
pub mod state;
pub mod term;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
pub mod view;

// Every row of the log starts with two blanks, where the selection draws its > and a space.
const LEAD: &str = "  ";
const MAX_SECRET_BYTES: usize = 65536;
const QUIT: &str = "stop ksproxy and close every target? y/n";
const MAX_SEARCH: i64 = 200;
// What the empty line of / says: what can be typed there.
const SEARCH_HINT: &str = "text to search, or #id to go to a call";
const PAGE: i64 = 10;
// A terminal sends each step of the wheel or the trackpad as the key up or down, and a swipe goes on after the fingers
// have left. An up that comes this long after the one before it, or later, is a new move.
const SCROLL_REST: Duration = Duration::from_millis(300);
// How long the way out waits for a drawing that a terminal does not take.
const LEAVE_LIMIT: Duration = Duration::from_secs(2);

pub struct ScreenOptions {
    pub io: Io,
    pub env: Env,
    pub input: Input,
    pub signals: ProcessSignals,
    /// What the header says of the projects.
    pub label: String,
    /// The names are PROJECT/TARGET.
    pub several: bool,
    /// The flags with which `expose` serves those projects.
    pub serves: String,
    /// `-v`: the earlier rows of the key h keep their texts.
    pub verbose: bool,
    /// The kinds of target, for the box of a row of the log.
    pub kinds: Arc<Kinds>,
}

// What the screen needs of the rows of `start`.
trait RowsSide: Send + Sync {
    fn id(&self) -> u64;
    fn attach(&self, sink: Arc<dyn Sink>);
    fn detach(&self);
    /// A line on standard error, past the screen.
    fn write_error(&self, text: &str);
}

impl RowsSide for Rows {
    fn id(&self) -> u64 {
        Rows::id(self)
    }
    fn attach(&self, sink: Arc<dyn Sink>) {
        Rows::attach(self, sink);
    }
    fn detach(&self) {
        Rows::detach(self);
    }
    fn write_error(&self, text: &str) {
        // An output that is closed takes no line.
        self.stream(Which::Stderr).write(text).ok();
    }
}

// What the screen is made of, but for the rows: the tests give stand-ins.
struct Parts {
    output: Arc<dyn Stream>,
    console: Arc<dyn Console>,
    send: Box<dyn Fn(Signal) + Send + Sync>,
    listen: Box<dyn Fn() -> broadcast::Receiver<Signal> + Send + Sync>,
    clock: Box<dyn Fn() -> Duration + Send + Sync>,
    kinds: Arc<Kinds>,
    env: Env,
    label: String,
    several: bool,
    serves: String,
    verbose: bool,
    // When this start began, in milliseconds since 1970.
    began: i64,
}

type Write = Arc<dyn Fn(String, String) -> Boxed<'static, Result<(), String>> + Send + Sync>;

// What one project gave the screen (`Registered`).
struct Project {
    project: Option<String>,
    reconnect: Reconnect,
    /// Saves a secret of this name.
    write: Write,
    rule_text: RuleFinder,
    item: ItemOf,
}

// A secret as the store takes it, overwritten when the write is over, also one that is dropped half way.
struct HiddenValue(Value);

impl Drop for HiddenValue {
    fn drop(&mut self) {
        clear_value(&mut self.0);
    }
}

// A hidden question on the bottom line. What was typed is a secret: no `Debug`.
struct Prompt {
    number: u64,
    value: Hidden,
    answer: oneshot::Sender<Typed>,
    // The mode that comes back after it.
    previous: Option<Mode>,
    // Asked in a scope of `ctrl_c_cancels` that has a stop: the end of the screen leaves it to that stop. In Node the
    // code that asked goes on only after the whole of the stop of start, which fires it.
    stopped_by_scope: bool,
}

struct Ui {
    state: State,
    term: Term,
    projects: Vec<Arc<Project>>,
    // The row of each STARTED call.
    calls: HashMap<String, u64>,
    // The piece of a line that waits for its end, of each stream.
    buffers: [String; 2],
    web: Option<String>,
    local: Option<String>,
    // What `start` told of the row that comes next.
    seen: Option<RowInfo>,
    opened: bool,
    closed: bool,
    // A drawing is asked for.
    dirty: bool,
    // Nothing is composed before this time: a question was just answered, and the next one may be on its way.
    held_until: Option<Duration>,
    prompts: Vec<Prompt>,
    asked: u64,
    // When the last up reached the log, and whether f or End ended the scroll that it may belong to.
    last_up: Option<Duration>,
    scroll_ended: bool,
}

// How long the drawing waits after an answer: in Node the code that was answered asks its next question before the loop
// draws again, so the keys do not show between the two questions of a block.
const ANSWER_HOLD: Duration = Duration::from_millis(5);

struct Core {
    ui: Mutex<Ui>,
    // The terminal takes no drawing and a stop came.
    stuck: AtomicBool,
    // A task of the screen ended by a panic.
    broke: watch::Sender<bool>,
    rows: Box<dyn RowsSide>,
    send: Box<dyn Fn(Signal) + Send + Sync>,
    listen: Box<dyn Fn() -> broadcast::Receiver<Signal> + Send + Sync>,
    clock: Box<dyn Fn() -> Duration + Send + Sync>,
    kinds: Arc<Kinds>,
    several: bool,
    serves: String,
    verbose: bool,
    env: Env,
    // What the log file holds from before this is what the key h shows.
    began: i64,
    wake: Arc<Notify>,
    // One block of questions at a time, as the real terminal holds it.
    turn: Arc<tokio::sync::Mutex<()>>,
}

fn plain_of(line: &str) -> String {
    format!("{LEAD}{}", without_colour(line))
}

// The status that start wrote in colour in a line: where it stands in the row, its length and its colour code.
fn paint_of(line: &str) -> Option<Paint> {
    line.match_indices("\u{1b}[3").find_map(|(at, _)| {
        let rest = line.get(at + 2..)?;
        let code = ["31", "32", "33"].into_iter().find(|code| rest.starts_with(code))?;
        let (word, after) = rest.get(2..)?.strip_prefix('m')?.split_once('\u{1b}')?;
        after.starts_with("[0m").then(|| Paint {
            at: LEAD.len() + js::len(&without_colour(line.get(..at).unwrap_or_default())),
            len: js::len(word),
            code: code.to_owned(),
        })
    })
}

// The name of a secret that a target was SKIPPED for, or None: only a target that start skipped for a missing secret
// that can be typed, never for a variable of "from": "env" or a whole file.
fn secret_var_of(target: &Target) -> Option<String> {
    if target.status != Some("SKIPPED") {
        return None;
    }
    // `not_set_name` takes a plain name only, a letter or _ first, which is the check of the name of Node.
    let found = not_set_name(&target.reason).filter(|found| !found.env && !found.file)?;
    Some(found.name)
}

// canSecret: whether s asks for the secret of the selected target now.
fn offers_secret(state: &State) -> bool {
    state.focus == Focus::Table && state.selected_target().and_then(secret_var_of).is_some()
}

// Work that can block on the terminal: the other tasks of the runtime, those that hear the signals among them, go on on
// other threads meanwhile. A test with a runtime of one thread has no writer that blocks.
fn blocking<T>(work: impl FnOnce() -> T) -> T {
    let many = tokio::runtime::Handle::try_current()
        .is_ok_and(|runtime| runtime.runtime_flavor() == RuntimeFlavor::MultiThread);
    if many {
        tokio::task::block_in_place(work)
    } else {
        work()
    }
}

// What a key asks for that runs outside the lock.
enum Then {
    Nothing,
    Stop,
    Reconnect(usize),
    Secret(usize),
    Scroll(Key),
    /// The earlier rows of the log, which are read outside the lock.
    History,
}

// The text of a box as it is drawn on a screen of a width.
struct BoxText {
    title: String,
    lines: Vec<String>,
    close: Option<char>,
    width: Option<usize>,
    grows: bool,
}

// A box of whole lines, which is as wide and as high as they need: the key that opened it and closes it, and its least
// width.
#[derive(Clone, Copy)]
struct Wide {
    close: char,
    least: usize,
}

const CONNECT: Wide = Wide {
    close: 'a',
    least: CONNECT_WIDTH,
};
const MORE: Wide = Wide { close: '?', least: 0 };

// The box of the key ? as it is now: what it names follows the focus and the selected target.
fn more_of(state: &State) -> (Content, Vec<char>) {
    let reconnect = state.focus == Focus::Table && state.selected_target().is_some();
    more_box(reconnect, offers_secret(state))
}

// The text of a box, cut to the width of a box of a screen of `columns` columns: wrapped, or for a box of whole lines
// (`wide`), cut with an ellipsis.
fn box_text(content: Content, wide: Option<Wide>, columns: usize) -> BoxText {
    let Content { title, lines } = content;
    let Some(wide) = wide else {
        let inner = box_inner(columns);
        return BoxText {
            title,
            lines: lines.iter().flat_map(|line| wrap_text(line, inner)).collect(),
            close: None,
            width: None,
            grows: false,
        };
    };
    let width = popup_width(&lines, columns, wide.least);
    BoxText {
        title,
        lines: lines.iter().map(|line| fit(line, width as i64 - 4)).collect(),
        close: Some(wide.close),
        width: Some(width),
        grows: true,
    }
}

impl Ui {
    fn showing(&self) -> bool {
        self.opened && !self.closed
    }

    fn take_seen(&mut self, key: Option<u64>) -> Option<RowInfo> {
        let seen = self.seen.take();
        seen.filter(|info| key.is_none_or(|key| info.id == Some(key)))
    }

    fn project(&self, name: Option<&str>) -> Option<Arc<Project>> {
        let found = self.projects.iter().find(|one| one.project.as_deref() == name);
        found.cloned()
    }

    fn cancel_prompts(&mut self) {
        let mut left = Vec::new();
        while let Some(mut prompt) = self.prompts.pop() {
            self.state.mode = prompt.previous.take();
            if prompt.stopped_by_scope {
                left.push(prompt);
                continue;
            }
            // A question that was dropped hears nothing.
            prompt.answer.send(Typed::Cancelled).ok();
        }
        self.prompts = left;
    }
}

impl Core {
    fn now(&self) -> Duration {
        (self.clock)()
    }

    // The lock of the screen. A drawing holds it while it writes, so whoever comes meanwhile waits for it, as with Node,
    // where the write stops everything. None once a stop found that the terminal takes no drawing: then nothing waits.
    fn ui(&self) -> Option<MutexGuard<'_, Ui>> {
        if self.stuck.load(Ordering::SeqCst) {
            return None;
        }
        let taken = || match self.ui.try_lock() {
            Ok(ui) => Some(ui),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        taken().or_else(|| {
            blocking(|| {
                loop {
                    std::thread::sleep(Duration::from_millis(1));
                    if self.stuck.load(Ordering::SeqCst) {
                        return None;
                    }
                    if let Some(ui) = taken() {
                        return Some(ui);
                    }
                }
            })
        })
    }

    fn showing(&self) -> bool {
        self.ui().is_some_and(|ui| ui.showing())
    }

    // A drawing is asked for: many rows in a row make one.
    fn redraw(&self, ui: &mut Ui) {
        if ui.showing() {
            ui.dirty = true;
            self.wake.notify_one();
        }
    }

    fn note(&self, text: &str) {
        let Some(mut ui) = self.ui() else { return };
        ui.state.note = sanitize_for_terminal(text);
        self.redraw(&mut ui);
    }

    // The text of the box that is open, or None without one. It is made outside the lock: the rule text and the item are
    // read from the state of start.
    fn box_content(&self) -> Option<(Content, Option<Wide>)> {
        let (row, target, project) = {
            let ui = self.ui()?;
            match &ui.state.mode {
                Some(Mode::Box { of: BoxOf::Connect, .. }) => {
                    let lines = connect_lines(ui.web.as_deref(), ui.local.as_deref(), &self.serves);
                    let title = "Connect an agent".to_owned();
                    return Some((Content { title, lines }, Some(CONNECT)));
                }
                Some(Mode::Box { of: BoxOf::More, .. }) => return Some((more_of(&ui.state).0, Some(MORE))),
                Some(Mode::Box { of: BoxOf::Row(id), .. }) => {
                    let row = ui.state.row_of(*id).cloned();
                    let project = row.as_ref().and_then(|row| ui.project(row.project.as_deref()));
                    (row, None, project)
                }
                Some(Mode::Box {
                    of: BoxOf::Target(at), ..
                }) => {
                    let target = ui.state.targets.get(*at).cloned();
                    let project = target.as_ref().and_then(|target| ui.project(target.project.as_deref()));
                    (None, target, project)
                }
                _ => return None,
            }
        };
        let content = match (row, target) {
            (Some(row), _) => {
                let rule_text = project.as_ref().map(|project| &*project.rule_text);
                let rule_text = rule_text.map(|find| find as &ksp_base::audit::RuleText);
                row_box(&row, &self.kinds, self.several, rule_text)
            }
            (None, Some(target)) => {
                let item: Option<Item> = project.and_then(|project| (project.item)(&target.name));
                target_box(&target, item.as_ref())
            }
            (None, None) => Content {
                title: "row".to_owned(),
                lines: vec!["this row is no longer kept".to_owned()],
            },
        };
        Some((content, None))
    }

    // The lines of the screen now, with the box or the question over them.
    fn compose(&self) -> Vec<String> {
        {
            let Some(mut ui) = self.ui() else { return Vec::new() };
            let search = ui.state.search.clone();
            if let Some(Mode::Search { id, bottom, hint }) = &mut ui.state.mode {
                *bottom = match id {
                    Some(id) => format!(" /# {id}▌"),
                    None => format!(" / {search}▌"),
                };
                *hint = (id.is_none() && search.is_empty()).then_some(SEARCH_HINT);
            }
        }
        let content = self.box_content();
        let Some(mut ui) = self.ui() else { return Vec::new() };
        let size = ui.term.size();
        let boxed = content.map(|(content, wide)| box_text(content, wide, size.columns));
        if let (Some(text), Some(Mode::Box { keys, .. })) = (&boxed, &mut ui.state.mode) {
            *keys = Some(format!(" {}", box_keys(text.lines.len(), size, text.close, text.width)));
        }
        let lines = screen_lines(&mut ui.state, size);
        let color = ui.state.color;
        let (Some(text), Some(Mode::Box { scroll, .. })) = (boxed, &mut ui.state.mode) else {
            return lines;
        };
        *scroll = box_scroll(*scroll as i64, text.lines.len(), size.rows);
        let shown = BoxView {
            title: &text.title,
            lines: &text.lines,
            scroll: *scroll as i64,
            close: text.close,
            width: text.width,
            grows: text.grows,
        };
        box_over(&lines, &shown, size, color)
    }

    // The keys that move the text of a box: by a row, by the rows in view, to the start or to the end. The text is made
    // anew, so that each key counts from the lines that there are now.
    fn scroll_box(&self, key: &Key) {
        let Some((content, wide)) = self.box_content() else {
            return;
        };
        let Some(mut ui) = self.ui() else { return };
        let size = ui.term.size();
        let total = box_text(content, wide, size.columns).lines.len();
        let page = box_room(size.rows) as i64;
        let Some(Mode::Box { scroll, .. }) = &mut ui.state.mode else {
            return;
        };
        let step = match key {
            Key::Up => -1,
            Key::Down => 1,
            Key::PageUp => -page,
            Key::PageDown => page,
            Key::Home => i64::MIN,
            Key::End => i64::MAX,
            _ => return,
        };
        *scroll = box_scroll((*scroll as i64).saturating_add(step), total, size.rows);
        self.redraw(&mut ui);
    }

    // Draws what was asked for.
    fn flush(self: &Arc<Core>) {
        let now = self.now();
        let asked = self.ui().is_some_and(|mut ui| {
            if ui.held_until.is_some_and(|until| until > now) {
                return false;
            }
            ui.held_until = None;
            std::mem::take(&mut ui.dirty) && ui.showing()
        });
        if asked {
            let lines = self.compose();
            let now = self.now();
            if let Some(mut ui) = self.ui() {
                ui.term.draw(lines, now);
            }
            self.check_end();
        }
    }

    // The way out: the terminal is given back, then the rows go to the normal screen again. It is done on a thread of
    // its own, with a limit: a terminal that nobody reads takes no write, and a stop must end start all the same. After
    // the limit what start still says is dropped, and nothing waits for the screen.
    fn leave(self: &Arc<Core>) {
        let core = self.clone();
        let (done, gone) = std::sync::mpsc::channel::<()>();
        let worker = std::thread::Builder::new().name("ksproxy-screen-leave".to_owned());
        let spawned = worker.spawn(move || {
            core.give_back();
            done.send(()).ok();
        });
        // Without a thread it is done here.
        if spawned.is_err() {
            return self.give_back();
        }
        if blocking(|| gone.recv_timeout(LEAVE_LIMIT)) == Err(RecvTimeoutError::Timeout) {
            self.stuck.store(true, Ordering::SeqCst);
        }
        self.wake.notify_one();
    }

    fn give_back(&self) {
        {
            let Some(mut ui) = self.ui() else { return };
            if ui.closed {
                return;
            }
            ui.closed = true;
            ui.cancel_prompts();
            ui.term.close();
        }
        self.rows.detach();
        self.wake.notify_one();
    }

    fn stop_now(self: &Arc<Core>) {
        self.leave();
        (self.send)(Signal::Interrupt);
    }

    // The terminal may have ended on its own: then the screen closes and start is told, but for a signal that start
    // hears itself.
    fn check_end(self: &Arc<Core>) {
        let end = self.ui().and_then(|mut ui| ui.term.take_end());
        if let Some(end) = end {
            self.leave();
            if !matches!(end, End::Signal(_)) {
                (self.send)(Signal::HangUp);
            }
        }
    }

    // A row of the log from a line of text: a line start wrote with an id column, or a plain line that gets a blank id
    // (and its own key).
    fn add_line(&self, ui: &mut Ui, line: &str, info: Option<RowInfo>) {
        let text = plain_of(line);
        if let Some(info) = info {
            ui.state.add_row(Row {
                id: info.id.unwrap_or_default(),
                text,
                entry: info.entry,
                said: info.said,
                project: info.project,
                paint: paint_of(line),
                ..Row::default()
            });
            return;
        }
        if js::trim(&text).is_empty() {
            return;
        }
        let blank = " ".repeat(ID_WIDTH);
        let rest = text.strip_prefix(LEAD).unwrap_or(&text);
        ui.state.add_row(Row {
            id: self.rows.id(),
            text: format!("{LEAD}{blank}  {rest}"),
            ..Row::default()
        });
    }

    // What start tells of each row: the table follows the entries of the targets; the row itself comes next, to `text`
    // or `started`, which pair it with this.
    fn observe(&self, info: RowInfo) {
        let Some(mut ui) = self.ui() else { return };
        if let Some(entry) = &info.entry {
            ui.state.apply_entry(entry, info.project.as_deref());
        }
        ui.seen = info.id.is_some().then_some(info);
        self.redraw(&mut ui);
    }

    fn text(&self, name: Which, text: &str, whole: bool) {
        let Some(mut ui) = self.ui() else { return };
        let [out, errors] = &mut ui.buffers;
        let buffer = match name {
            Which::Stdout => out,
            Which::Stderr => errors,
        };
        buffer.push_str(text);
        let held = std::mem::take(buffer);
        let (lines, rest) = held.rsplit_once('\n').map_or((None, &*held), |(a, b)| (Some(a), b));
        buffer.push_str(rest);
        for line in lines.into_iter().flat_map(|lines| lines.split('\n')) {
            let info = if whole { ui.take_seen(None) } else { None };
            self.add_line(&mut ui, line, info);
        }
        self.redraw(&mut ui);
    }

    fn started(&self, row: Started) {
        let Some(mut ui) = self.ui() else { return };
        ui.calls.insert(row.call_id, row.id);
        let info = ui.take_seen(Some(row.id)).unwrap_or(RowInfo {
            id: Some(row.id),
            entry: None,
            said: None,
            project: None,
            stream: Which::Stdout,
        });
        self.add_line(&mut ui, &row.text, Some(info));
        self.redraw(&mut ui);
    }

    // The place of the STARTED row of a call that ended.
    fn take(self: &Arc<Core>, call_id: &str) -> Option<Slot> {
        let ui = &mut *self.ui()?;
        let id = ui.calls.remove(call_id)?;
        let Some(row) = ui.state.row_of(id).cloned() else {
            // A row that is no longer kept: the result is a new row with its id.
            let replace = Box::new(|_: &str| false);
            return Some(Slot { id, ts: None, replace });
        };
        let ts = row.entry.as_ref().and_then(|entry| entry.get("ts"));
        let ts = ts.and_then(Value::as_str).map(str::to_owned);
        let core = Arc::downgrade(self);
        let replace = Box::new(move |text: &str| {
            let Some(core) = core.upgrade() else {
                return false;
            };
            let Some(mut ui) = core.ui() else {
                return false;
            };
            let entry: Option<Object> = ui.take_seen(Some(id)).and_then(|info| info.entry);
            ui.state.add_row(Row {
                id,
                text: plain_of(text),
                entry: entry.or(row.entry),
                said: row.said,
                project: row.project,
                paint: paint_of(text),
                ..Row::default()
            });
            core.redraw(&mut ui);
            true
        });
        Some(Slot { id, ts, replace })
    }

    fn add_project(&self, project: Project) {
        let Some(mut ui) = self.ui() else { return };
        // A project that registers again keeps its place: the order of the projects is that of the earlier rows of one
        // time. The old one is dropped after the lock.
        let at = ui.projects.iter().position(|one| one.project == project.project);
        let project = Arc::new(project);
        let old = match at.and_then(|at| ui.projects.get_mut(at)) {
            Some(kept) => Some(std::mem::replace(kept, project)),
            None => {
                ui.projects.push(project);
                None
            }
        };
        drop(ui);
        drop(old);
    }

    // Puts a hidden question on the bottom line. A box that was open shows again after it.
    fn push_prompt(self: &Arc<Core>, prompt: &str, stopped_by_scope: bool) -> Option<(u64, oneshot::Receiver<Typed>)> {
        let mut ui = self.ui()?;
        if ui.closed {
            return None;
        }
        ui.held_until = None;
        ui.asked += 1;
        let number = ui.asked;
        let bottom = format!(" {}", sanitize_for_terminal(prompt));
        let previous = ui.state.mode.replace(Mode::Prompt { bottom, number });
        let (answer, heard) = oneshot::channel();
        ui.prompts.push(Prompt {
            number,
            value: Hidden::with_room(MAX_SECRET_BYTES),
            answer,
            previous,
            stopped_by_scope,
        });
        self.redraw(&mut ui);
        Some((number, heard))
    }

    // Ends a question: the mode from before it comes back.
    fn finish(&self, ui: &mut Ui, number: u64, answer: Option<Typed>) {
        let Some(at) = ui.prompts.iter().position(|prompt| prompt.number == number) else {
            return;
        };
        let prompt = ui.prompts.remove(at);
        ui.state.mode = prompt.previous;
        // As long as the text, for the one who asked wipes what it gets.
        let answer = answer.unwrap_or_else(|| Typed::Text(prompt.value.to_string()));
        // A question that was dropped hears nothing.
        if let Err(Typed::Text(unheard)) = prompt.answer.send(answer) {
            drop(Hidden::from(unheard));
        }
        ui.held_until = Some(self.now() + ANSWER_HOLD);
        self.redraw(ui);
    }

    fn prompt_key(&self, ui: &mut Ui, number: u64, key: &Key) {
        match key {
            Key::Enter => return self.finish(ui, number, None),
            Key::Esc | Key::CtrlC => return self.finish(ui, number, Some(Typed::Cancelled)),
            _ => {}
        }
        let Some(prompt) = ui.prompts.iter_mut().find(|prompt| prompt.number == number) else {
            return;
        };
        match key {
            Key::Backspace => prompt.value.pop(),
            Key::Space => prompt.value.push(' '),
            Key::Sign(sign) if prompt.value.len() + sign.len_utf8() <= MAX_SECRET_BYTES => prompt.value.push(*sign),
            _ => {}
        }
    }

    // A paste goes only where text is typed: a secret or a search; anywhere else it is nothing.
    fn paste(&self, ui: &mut Ui, text: &str) {
        match ui.state.mode {
            Some(Mode::Prompt { number, .. }) => {
                let prompt = ui.prompts.iter_mut().find(|prompt| prompt.number == number);
                if let Some(prompt) = prompt.filter(|prompt| prompt.value.len() + text.len() <= MAX_SECRET_BYTES) {
                    prompt.value.push_str(text);
                }
            }
            Some(Mode::Search { .. }) => paste_search(&mut ui.state, text),
            _ => {}
        }
    }

    fn mode_key(&self, ui: &mut Ui, key: &Key) -> Then {
        let mut then = Then::Nothing;
        match ui.state.mode.take() {
            Some(Mode::Prompt { bottom, number }) => {
                ui.state.mode = Some(Mode::Prompt { bottom, number });
                self.prompt_key(ui, number, key);
            }
            Some(Mode::Confirm { yes, .. }) => {
                if *key == Key::Sign('y') {
                    then = match yes {
                        Confirm::Quit => Then::Stop,
                        Confirm::Reconnect(at) => Then::Reconnect(at),
                    };
                }
            }
            Some(Mode::Box { of, scroll, keys }) => {
                let close = match of {
                    BoxOf::Connect => CONNECT.close,
                    BoxOf::More => MORE.close,
                    BoxOf::Row(_) | BoxOf::Target(_) => 'v',
                };
                if *key == Key::Esc || *key == Key::Sign(close) {
                    return then;
                }
                // A key that the box of ? names closes it and does what it does from the screen.
                if of == BoxOf::More && matches!(key, Key::Sign(sign) if more_of(&ui.state).1.contains(sign)) {
                    return self.screen_key(ui, key);
                }
                ui.state.mode = Some(Mode::Box { of, scroll, keys });
                then = Then::Scroll(key.clone());
            }
            // The line of /: a text to search, or the id of a row to go to.
            Some(Mode::Search { mut id, bottom, hint }) => {
                match (key, &mut id) {
                    (Key::Enter, _) => {
                        go_to_id(&mut ui.state, id.as_deref().unwrap_or_default());
                        return then;
                    }
                    (Key::Esc, _) => {
                        ui.state.search.clear();
                        return then;
                    }
                    (Key::Backspace, Some(typed)) => {
                        // Backspace over the # is a text search again.
                        if typed.pop().is_none() {
                            id = None;
                        }
                    }
                    (Key::Sign(sign), Some(typed)) => type_id(typed, *sign),
                    (_, Some(_)) => {}
                    (Key::Sign('#'), None) if ui.state.search.is_empty() => id = Some(String::new()),
                    (Key::Backspace, None) => drop(ui.state.search.pop()),
                    (Key::Space, None) => search_more(&mut ui.state, " "),
                    (Key::Sign(sign), None) => search_more(&mut ui.state, &sign.to_string()),
                    _ => {}
                }
                ui.state.mode = Some(Mode::Search { id, bottom, hint });
            }
            None => {}
        }
        then
    }

    fn table_key(&self, ui: &mut Ui, key: &Key) -> Then {
        // A page is the rows of targets that the list shows.
        let page = list_size(ui.state.targets.len(), ui.term.size().rows) as i64;
        let state = &mut ui.state;
        let moved = match key {
            Key::Up => -1,
            Key::Down => 1,
            Key::PageUp => -page,
            Key::PageDown => page,
            Key::Home => i64::MIN,
            Key::End => i64::MAX,
            _ => 0,
        };
        if matches!(
            key,
            Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Home | Key::End
        ) {
            state.move_table(moved);
            return Then::Nothing;
        }
        let at = state.table_sel;
        let Some(target) = state.selected_target() else {
            return Then::Nothing;
        };
        match key {
            Key::Sign('v') => {
                state.mode = Some(Mode::Box {
                    of: BoxOf::Target(at),
                    scroll: 0,
                    keys: None,
                });
            }
            Key::Sign('r') => {
                if target.status != Some("UP") {
                    return Then::Reconnect(at);
                }
                let bottom = format!(" {} is up: reconnect? y/n", target.name);
                let yes = Confirm::Reconnect(at);
                state.mode = Some(Mode::Confirm { bottom, yes });
            }
            Key::Sign('s') if secret_var_of(target).is_some() => return Then::Secret(at),
            _ => {}
        }
        Then::Nothing
    }

    fn follow(&self, ui: &mut Ui, on: bool) {
        ui.state.set_follow(on);
        let now = self.now();
        ui.scroll_ended = on && ui.last_up.is_some_and(|last| now.saturating_sub(last) < SCROLL_REST);
    }

    // One row up in the log. The rest of a scroll that f or End ended moves nothing, else it would leave the newest row
    // again.
    fn up_in_log(&self, ui: &mut Ui) {
        let now = self.now();
        let goes_on = ui.last_up.is_some_and(|last| now.saturating_sub(last) < SCROLL_REST);
        ui.last_up = Some(now);
        if ui.scroll_ended && goes_on {
            return;
        }
        ui.scroll_ended = false;
        ui.state.move_log(-1);
    }

    fn log_key(&self, ui: &mut Ui, key: &Key) {
        match key {
            Key::Up => self.up_in_log(ui),
            Key::Down => ui.state.move_log(1),
            Key::PageUp => ui.state.move_log(-PAGE),
            Key::PageDown => ui.state.move_log(PAGE),
            Key::Home => ui.state.move_log(i64::MIN),
            Key::End => self.follow(ui, true),
            Key::Sign('f') => {
                let on = !ui.state.follow;
                self.follow(ui, on);
            }
            Key::Sign('v') => {
                let row = ui.state.selected_row().filter(|row| !row.marker);
                if let Some(id) = row.map(|row| row.id) {
                    let of = BoxOf::Row(id);
                    ui.state.mode = Some(Mode::Box {
                        of,
                        scroll: 0,
                        keys: None,
                    });
                }
            }
            Key::Sign('/') => {
                ui.state.mode = Some(Mode::Search {
                    id: None,
                    bottom: String::new(),
                    hint: None,
                });
            }
            Key::Esc => ui.state.search.clear(),
            _ => {}
        }
    }

    // The key h: the earlier rows of the log above the rows of this run, or away again. The focus goes to the log.
    fn toggle_history(&self, ui: &mut Ui) -> Then {
        ui.state.focus = Focus::Log;
        if ui.state.shows_history() {
            ui.state.hide_history();
            return Then::Nothing;
        }
        Then::History
    }

    // Reads the earlier rows and puts them above. Outside the lock: the rule texts are read from the state of start.
    fn show_history(&self) {
        let asked = self.ui().map(|ui| {
            let projects = ui.projects.iter().map(|one| history::Project {
                project: one.project.clone(),
                rule_text: one.rule_text.clone(),
            });
            (projects.collect::<Vec<_>>(), ui.state.color)
        });
        let Some((projects, color)) = asked else { return };
        let options = history::Options {
            before: self.began,
            several: self.several,
            verbose: self.verbose,
            color,
        };
        let found = blocking(|| history::earlier_rows(&self.kinds, &self.env, &projects, options));
        self.put_history(found);
    }

    // Puts the earlier rows of the log above the rows of this run.
    fn put_history(&self, found: Vec<history::Earlier>) {
        if found.is_empty() {
            return self.note("no earlier rows in the log");
        }
        let rows = found.into_iter().enumerate().map(|(at, row)| Row {
            id: earlier_id(at),
            text: plain_of(&row.line),
            paint: paint_of(&row.line),
            entry: Some(row.entry),
            project: row.project,
            earlier: true,
            ..Row::default()
        });
        let Some(mut ui) = self.ui() else { return };
        ui.state.show_history(rows.collect());
        self.redraw(&mut ui);
    }

    // A key on the screen, with no box, question or input open.
    fn screen_key(&self, ui: &mut Ui, key: &Key) -> Then {
        let open = |ui: &mut Ui, of| {
            ui.state.mode = Some(Mode::Box {
                of,
                scroll: 0,
                keys: None,
            });
        };
        match key {
            Key::Sign('q') => {
                ui.state.mode = Some(Mode::Confirm {
                    bottom: format!(" {QUIT}"),
                    yes: Confirm::Quit,
                });
            }
            Key::Sign('a') => open(ui, BoxOf::Connect),
            Key::Sign('?') => open(ui, BoxOf::More),
            Key::Sign('t') => ui.state.toggle_table(),
            Key::Tab => ui.state.focus_next(),
            Key::Sign('h') => return self.toggle_history(ui),
            _ if ui.state.focus == Focus::Table => return self.table_key(ui, key),
            _ => self.log_key(ui, key),
        }
        Then::Nothing
    }

    fn on_key(self: &Arc<Core>, key: Key) {
        if key == Key::CtrlC {
            return self.stop_now();
        }
        let then = {
            let Some(mut ui) = self.ui() else { return };
            let ui = &mut *ui;
            ui.state.note.clear();
            let then = match &key {
                Key::Paste(text) => {
                    self.paste(ui, text);
                    Then::Nothing
                }
                _ if ui.state.mode.is_some() => self.mode_key(ui, &key),
                _ => self.screen_key(ui, &key),
            };
            self.redraw(ui);
            then
        };
        self.check_end();
        match then {
            Then::Nothing => {}
            Then::Stop => self.stop_now(),
            Then::Reconnect(at) => self.reconnect(at),
            Then::Secret(at) => self.secret_flow(at),
            Then::Scroll(key) => self.scroll_box(&key),
            Then::History => self.show_history(),
        }
    }

    // The target at this place of the table, with its project.
    fn target_at(&self, at: usize) -> Option<(Target, Option<Arc<Project>>)> {
        let ui = self.ui()?;
        let target = ui.state.targets.get(at)?.clone();
        let project = ui.project(target.project.as_deref());
        Some((target, project))
    }

    // Reconnects a target through the handle of its start, as ksproxy reconnect does: the rows of it come through the
    // log.
    fn reconnect(self: &Arc<Core>, at: usize) {
        let Some((target, project)) = self.target_at(at) else {
            return;
        };
        let Some(project) = project else {
            return self.note("this target cannot be reconnected now");
        };
        let core = Arc::downgrade(self);
        let send: Reply = Arc::new(move |message: &Message| {
            let line = match message {
                Message::Line(line) | Message::Error(line) => sanitize_for_terminal(line),
                Message::Wait => "waiting for the passphrase of the store".to_owned(),
                Message::Login(_) | Message::End(_) => return true,
            };
            if let Some(core) = core.upgrade() {
                let Some(mut ui) = core.ui() else { return true };
                core.add_line(&mut ui, &line, None);
                core.redraw(&mut ui);
            }
            true
        });
        let going = (project.reconnect)(target.name, send);
        let core = Arc::downgrade(self);
        watched(core.clone(), async move {
            if let (false, Some(core)) = (going.await, core.upgrade()) {
                core.note("the reconnect failed");
            }
        });
    }

    // Asks for the missing secret of a target, saves it and reconnects.
    fn secret_flow(self: &Arc<Core>, at: usize) {
        let Some((target, project)) = self.target_at(at) else {
            return;
        };
        let Some(name) = secret_var_of(&target) else {
            return;
        };
        let Some(project) = project else {
            return self.note("this target cannot be changed now");
        };
        // The question takes the keys from this one on.
        let Some((_, answer)) = self.push_prompt(&format!("{name} (typed hidden): "), false) else {
            return;
        };
        let core = Arc::downgrade(self);
        watched(core.clone(), async move {
            let answer = answer.await;
            let Some(core) = core.upgrade() else {
                return;
            };
            let Ok(Typed::Text(value)) = answer else {
                return core.note("nothing changed");
            };
            if value.is_empty() {
                return core.note("nothing changed");
            }
            if let Err(error) = (project.write)(name.clone(), value).await {
                return core.note(&error);
            }
            core.note(&format!("remembered {name}"));
            core.reconnect(at);
        });
    }

    // One piece of the input; an empty piece is its end.
    fn input(self: &Arc<Core>, bytes: &[u8]) {
        let now = self.now();
        let Some(keys) = self.ui().map(|mut ui| ui.term.input(bytes, now)) else {
            return;
        };
        self.check_end();
        self.give(&keys);
    }

    fn input_failed(self: &Arc<Core>, error: &io::Error) {
        if let Some(mut ui) = self.ui() {
            ui.term.input_failed(error);
        }
        self.check_end();
    }

    fn give(self: &Arc<Core>, keys: &[Key]) {
        for key in keys {
            if self.ui().is_none_or(|ui| ui.term.phase() != Phase::Full) {
                return;
            }
            self.on_key(key.clone());
        }
    }

    fn signal(self: &Arc<Core>, signal: Signal) {
        if !self.showing() {
            return;
        }
        if signal == Signal::Interrupt {
            // start hears the signal itself: the terminal is given back first.
            return self.leave();
        }
        let now = self.now();
        {
            let Some(mut ui) = self.ui() else { return };
            ui.term.signal(signal, now);
            if signal == Signal::Resize {
                self.redraw(&mut ui);
            }
        }
        self.check_end();
    }

    fn timers(self: &Arc<Core>) {
        let now = self.now();
        let Some(keys) = self.ui().map(|mut ui| ui.term.timers(now)) else {
            return;
        };
        self.check_end();
        self.give(&keys);
    }

    // How long until the next timer of the terminal.
    fn wait(&self) -> Option<Duration> {
        let ui = self.ui()?;
        let due = ui.term.next_timer().into_iter().chain(ui.held_until).min()?;
        drop(ui);
        Some(due.saturating_sub(self.now()))
    }
}

fn search_more(state: &mut State, text: &str) {
    state.search = js::slice(&format!("{}{text}", state.search), 0, Some(MAX_SEARCH));
}

// A sign after the #: only 0-9 and a-f, up to the characters of an id.
fn type_id(typed: &mut String, sign: char) {
    if sign.is_ascii_hexdigit() && typed.len() < ID_WIDTH {
        typed.push(sign.to_ascii_lowercase());
    }
}

// A paste into the line of / works like typing: after a #, or with a # first into the empty line, it is an id.
fn paste_search(state: &mut State, text: &str) {
    let empty = state.search.is_empty();
    let Some(Mode::Search { id, .. }) = &mut state.mode else {
        return;
    };
    if id.is_none() && !(empty && text.starts_with('#')) {
        return search_more(state, text);
    }
    let typed = id.get_or_insert_default();
    text.chars().for_each(|sign| type_id(typed, sign));
}

fn go_to_id(state: &mut State, text: &str) {
    if !text.is_empty() && !state.select_id_start(text) {
        state.note = format!("no row with an id that starts with {text}");
    }
}

// What start says of a fault of its own, and ends with. The words of a panic can hold a value: never print them.
const FAULT: &str = "internal error";

// Runs a task of the screen. A panic of it gives the terminal back, writes the line that the panic itself could not show,
// and tells start, which ends as with any error of its own.
fn watched(core: Weak<Core>, work: impl Future<Output = ()> + Send + 'static) {
    let work = tokio::spawn(work);
    tokio::spawn(async move {
        if work.await.is_err_and(|ended| ended.is_panic())
            && let Some(core) = core.upgrade()
        {
            core.leave();
            core.rows.write_error(&format!("ksproxy: {FAULT}\n"));
            core.broke.send_replace(true);
        }
    });
}

// Closes the screen when its task ends: also in a panic, and when the runtime goes.
struct Closes(Weak<Core>);

impl Drop for Closes {
    fn drop(&mut self) {
        if let Some(core) = self.0.upgrade() {
            core.leave();
        }
    }
}

// The one task of an open screen: it reads the keys and the signals, and draws. It holds the screen only while it works.
async fn drive(closes: Closes, wake: Arc<Notify>, mut keys: Box<dyn Keys>, mut signals: broadcast::Receiver<Signal>) {
    let mut listening = true;
    loop {
        let wait = {
            let Some(core) = closes.0.upgrade() else {
                return;
            };
            blocking(|| core.flush());
            if !core.showing() {
                return;
            }
            core.wait()
        };
        tokio::select! {
            piece = keys.next() => {
                let Some(core) = closes.0.upgrade() else { return };
                match piece {
                    Ok(piece) => blocking(|| core.input(&piece)),
                    Err(error) => blocking(|| core.input_failed(&error)),
                }
            }
            signal = signals.recv(), if listening => {
                let Some(core) = closes.0.upgrade() else { return };
                match signal {
                    Ok(signal) => blocking(|| core.signal(signal)),
                    Err(broadcast::error::RecvError::Lagged(_)) => blocking(|| core.signal(Signal::Resize)),
                    Err(broadcast::error::RecvError::Closed) => listening = false,
                }
            }
            () = wake.notified() => {}
            () = tokio::time::sleep(wait.unwrap_or_default()), if wait.is_some() => {
                let Some(core) = closes.0.upgrade() else { return };
                blocking(|| core.timers());
            }
        }
    }
}

// What the sink of `Rows` is: it holds the screen by `Weak`.
struct Shown(Weak<Core>);

impl Sink for Shown {
    fn text(&self, name: Which, text: &str, whole: bool) {
        if let Some(core) = self.0.upgrade() {
            core.text(name, text, whole);
        }
    }
    fn started(&self, row: Started) {
        if let Some(core) = self.0.upgrade() {
            core.started(row);
        }
    }
    fn take(&self, call_id: &str) -> Option<Slot> {
        self.0.upgrade()?.take(call_id)
    }
}

async fn any_stopped(stops: Vec<Stop>) {
    let mut stops = stops.into_iter();
    match (stops.next(), stops.next()) {
        (Some(one), Some(other)) => tokio::select! {
            () = stopped(one) => {}
            () = stopped(other) => {}
        },
        (Some(one), None) => stopped(one).await,
        (None, _) => std::future::pending().await,
    }
}

// A question of the bottom line that is waited for. Its drop takes it off the line.
struct Asked<'a> {
    core: &'a Core,
    number: u64,
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        let Some(mut ui) = self.core.ui() else { return };
        self.core.finish(&mut ui, self.number, Some(Typed::Cancelled));
    }
}

// One hidden question on the bottom line.
async fn ask_bottom(core: &Arc<Core>, prompt: &str, stop: Option<Stop>) -> Typed {
    // The scope of `ctrl_c_cancels`: its stop ends the question, and the first question of it tells `before_block` (the
    // owner who asked for a reconnect is then told to look at the terminal).
    let scope = cancel_scope();
    let scoped = scope.as_ref().and_then(|scope| scope.stop());
    let stops: Vec<Stop> = [stop, scoped.clone()].into_iter().flatten().collect();
    let fired = stops.iter().any(|stop| *stop.borrow());
    if let Some(scope) = scope.filter(|_| !fired) {
        scope.tell_before_block();
    }
    if fired {
        return Typed::Cancelled;
    }
    let Some((number, answer)) = core.push_prompt(prompt, scoped.is_some()) else {
        return Typed::Cancelled;
    };
    let _asked = Asked { core, number };
    tokio::select! {
        biased;
        answer = answer => answer.unwrap_or(Typed::Cancelled),
        () = any_stopped(stops) => Typed::Cancelled,
    }
}

// The terminal that start asks its questions through: the real one until the screen is open, then the bottom line.
struct ScreenTerminal {
    core: Weak<Core>,
    real: Arc<dyn OwnerTerminal>,
}

impl ScreenTerminal {
    fn of(core: &Arc<Core>, real: Arc<dyn OwnerTerminal>) -> ScreenTerminal {
        ScreenTerminal {
            core: Arc::downgrade(core),
            real,
        }
    }

    // The screen, while it shows.
    fn screen(&self) -> Option<Arc<Core>> {
        self.core.upgrade().filter(|core| core.showing())
    }

    fn note_on(&self, text: &str) -> bool {
        let shown = self.screen();
        if let Some(core) = &shown {
            core.text(Which::Stderr, &format!("{text}\n"), false);
        }
        shown.is_some()
    }
}

impl Exclusive for ScreenTerminal {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        let Some(core) = self.screen() else {
            return self.real.run(work);
        };
        Box::pin(async move {
            let free = core.turn.clone().try_lock_owned();
            let waited = free.is_err();
            let _turn = match free {
                Ok(turn) => turn,
                Err(_) => core.turn.clone().lock_owned().await,
            };
            work(waited);
        })
    }
}

impl OwnerTerminal for ScreenTerminal {
    fn can_ask(&self) -> bool {
        self.screen().is_some() || self.real.can_ask()
    }

    fn exclusive(&self, hidden: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        Box::pin(async move {
            let (real, turn) = match self.screen() {
                Some(core) => (None, Some(core.turn.clone().lock_owned().await)),
                None => (Some(self.real.exclusive(hidden).await), None),
            };
            Box::new(ScreenTurn {
                terminal: self,
                hidden,
                real,
                _turn: turn,
            }) as Box<dyn Turn + '_>
        })
    }

    fn note(&self, text: &str) {
        if !self.note_on(text) {
            self.real.note(text);
        }
    }

    fn ctrl_c_cancels<'a>(
        &'a self,
        stop: Option<Stop>,
        before_block: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        if self.screen().is_none() {
            return self.real.ctrl_c_cancels(stop, before_block, work);
        }
        // The one scope of the process, so that `spawn_within` carries it to the bottom line too.
        within_cancel_scope(stop, before_block, work)
    }

    fn stop(&self) {
        self.real.stop();
    }

    fn stopped(&self) -> bool {
        self.real.stopped()
    }
}

// A turn: of the real terminal when it was taken before the screen showed. Each question goes where the terminal is
// then.
struct ScreenTurn<'t> {
    terminal: &'t ScreenTerminal,
    hidden: bool,
    real: Option<Box<dyn Turn + 't>>,
    _turn: Option<OwnedMutexGuard<()>>,
}

impl Turn for ScreenTurn<'_> {
    fn ask<'a>(&'a mut self, prompt: &'a str, stop: Option<Stop>) -> Boxed<'a, Typed> {
        Box::pin(async move {
            if let Some(core) = self.terminal.screen() {
                return ask_bottom(&core, prompt, stop).await;
            }
            match &mut self.real {
                Some(real) => real.ask(prompt, stop).await,
                None => {
                    let mut real = self.terminal.real.exclusive(self.hidden).await;
                    real.ask(prompt, stop).await
                }
            }
        })
    }

    fn note(&mut self, text: &str) {
        if self.terminal.note_on(text) {
            return;
        }
        match &mut self.real {
            Some(real) => real.note(text),
            None => self.terminal.real.note(text),
        }
    }

    fn ended(&self) -> bool {
        self.real.as_ref().is_some_and(|real| real.ended())
    }
}

/// The screen (`makeScreen`). **Drop** and `close` give the terminal back, also in a panic. The sink that `Rows` keeps
/// holds it by `Weak`; `Host::screen` is a strong `Arc` until `start` ends. `close` also forgets every `Registered`. The
/// command line calls `close` and `ksp_ssh::route_master_stderr(None)` on every way out.
pub struct Screen {
    core: Arc<Core>,
    // The terminal of the questions before the screen opens.
    real: Arc<dyn OwnerTerminal>,
    rows: Option<Rows>,
    // `beforeOpen`: what runs once when the full screen is about to open.
    before_open: Mutex<Option<BeforeOpen>>,
}

/// See [`Screen::before_open`].
pub type BeforeOpen = Box<dyn FnOnce() + Send>;

impl Screen {
    pub fn new(options: ScreenOptions) -> Screen {
        let ScreenOptions {
            io,
            env,
            input,
            signals,
            label,
            several,
            serves,
            verbose,
            kinds,
        } = options;
        let origin = Instant::now();
        let (send, listen) = (signals.clone(), signals.clone());
        let parts = Parts {
            output: io.stderr.clone(),
            console: input.console(&io, signals.interrupt()),
            send: Box::new(move |signal| send.send(signal)),
            listen: Box::new(move || listen.subscribe()),
            clock: Box::new(move || origin.elapsed()),
            kinds,
            env: env.clone(),
            label,
            several,
            serves,
            verbose,
            began: ksp_base::time::now_ms(),
        };
        let mut rows = None;
        let mut screen = Screen::assemble(parts, |observe| {
            let made = Rows::new(&io, &env, &signals, Some(observe));
            let real = made.guard(input.terminal_of_start(&io, signals.interrupt()));
            rows = Some(made.clone());
            (Box::new(made), real)
        });
        screen.rows = rows;
        screen
    }

    /// `beforeOpen` of `makeScreen`: `run` is called once, while the normal screen still shows, when the full screen is
    /// about to open. A screen that never opens does not call it.
    pub fn before_open(&self, run: BeforeOpen) {
        *self
            .before_open
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(run);
    }

    // `rows_of` makes the rows, which tell the screen of each row, and the real terminal, guarded by them.
    fn assemble(parts: Parts, rows_of: impl FnOnce(Observe) -> (Box<dyn RowsSide>, Arc<dyn OwnerTerminal>)) -> Screen {
        let cell = Arc::new(OnceLock::<Weak<Core>>::new());
        let observed = cell.clone();
        let (rows, real) = rows_of(Arc::new(move |info| {
            if let Some(core) = observed.get().and_then(Weak::upgrade) {
                core.observe(info);
            }
        }));
        let color = !parts.env.contains_key("NO_COLOR") && parts.env.get("TERM").is_none_or(|term| term != "dumb");
        let state = State::new(&parts.label, color);
        let core = Arc::new(Core {
            stuck: AtomicBool::new(false),
            broke: watch::Sender::new(false),
            ui: Mutex::new(Ui {
                state,
                term: Term::new(parts.output, parts.console),
                projects: Vec::new(),
                calls: HashMap::new(),
                buffers: Default::default(),
                web: None,
                local: None,
                seen: None,
                opened: false,
                closed: false,
                dirty: false,
                held_until: None,
                prompts: Vec::new(),
                asked: 0,
                last_up: None,
                scroll_ended: false,
            }),
            rows,
            send: parts.send,
            listen: parts.listen,
            clock: parts.clock,
            kinds: parts.kinds,
            several: parts.several,
            serves: parts.serves,
            verbose: parts.verbose,
            env: parts.env,
            began: parts.began,
            wake: Arc::default(),
            turn: Arc::default(),
        });
        // The one setting of the cell.
        cell.set(Arc::downgrade(&core)).ok();
        Screen {
            core,
            real,
            rows: None,
            before_open: Mutex::new(None),
        }
    }

    /// `host.rows`.
    pub fn rows(&self) -> Rows {
        // `new` sets them; only the tests of this crate make a screen without.
        self.rows.clone().expect("the rows of a screen that new made")
    }

    /// `host.terminal`: the real terminal, guarded by the rows, until the screen is open; then its bottom line.
    pub fn terminal(&self) -> Arc<dyn OwnerTerminal> {
        Arc::new(ScreenTerminal::of(&self.core, self.real.clone()))
    }

    /// A line that a program wrote on its own, such as the ssh of a connection: a row of the log while the screen shows,
    /// else a line on the normal screen, cleaned either way.
    pub fn say(&self, line: &str) {
        let line = format!("ssh: {}", sanitize_for_terminal(line));
        let core = &self.core;
        {
            let Some(mut ui) = core.ui() else { return };
            if ui.showing() {
                core.add_line(&mut ui, &line, None);
                core.redraw(&mut ui);
                return;
            }
        }
        core.rows.write_error(&format!("{line}\n"));
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.core.leave();
    }
}

impl ScreenHost for Screen {
    fn targets(&self, chosen: &[ChosenName]) {
        if let Some(mut ui) = self.core.ui() {
            ui.state.set_targets(chosen);
        }
    }

    fn register(&self, project: Registered) {
        let Registered {
            project,
            reconnect,
            vault,
            rule_text,
            item,
        } = project;
        let write: Write = Arc::new(move |name: String, value: String| {
            let vault = vault.clone();
            let value = HiddenValue(Value::String(value));
            Box::pin(async move { vault.write("secret", &name, &value.0).await })
        });
        self.core.add_project(Project {
            project,
            reconnect,
            write,
            rule_text,
            item,
        });
    }

    fn connect(&self, part: Connect) {
        let Some(mut ui) = self.core.ui() else { return };
        match part {
            Connect::Web(address) => ui.web = Some(address),
            Connect::WebEnded => ui.web = Some("ended".to_owned()),
            Connect::Local(command) => ui.local = Some(command),
        }
        self.core.redraw(&mut ui);
    }

    fn open(&self) -> Result<(), String> {
        let core = &self.core;
        // Before the terminal is taken, so that no signal is missed.
        let signals = (core.listen)();
        let keys = {
            let Some(mut ui) = core.ui() else { return Ok(()) };
            if ui.opened || ui.closed {
                return Ok(());
            }
            let before = self
                .before_open
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            if let Some(before) = before {
                before();
            }
            match ui.term.open() {
                Ok(keys) => {
                    ui.opened = true;
                    ui.seen = None;
                    keys
                }
                Err(error) => {
                    ui.closed = true;
                    return Err(error.to_string());
                }
            }
        };
        core.rows.attach(Arc::new(Shown(Arc::downgrade(core))));
        if let Some(mut ui) = core.ui() {
            core.redraw(&mut ui);
        }
        let closes = Closes(Arc::downgrade(core));
        watched(Arc::downgrade(core), drive(closes, core.wake.clone(), keys, signals));
        Ok(())
    }

    fn failed(&self) -> Boxed<'static, String> {
        let mut broke = self.core.broke.subscribe();
        Box::pin(async move {
            // A screen that is gone has not failed.
            if broke.wait_for(|broke| *broke).await.is_err() {
                std::future::pending::<()>().await;
            }
            FAULT.to_owned()
        })
    }

    fn close(&self) {
        self.core.leave();
        // Dropped outside the lock.
        let projects = self.core.ui().map(|mut ui| std::mem::take(&mut ui.projects));
        drop(projects);
    }
}
