//! src/web/state.js: the state of the web page of `ksproxy start --view`.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use ksp_base::audit::{FieldOptions, log_fields, rule_shown};
use ksp_base::js::{self, path};
use ksp_base::own::own_name_of_tool;
use ksp_base::paths::PROJECT_DEFAULT;
use ksp_base::rules_id::target_rules_id;
use ksp_base::session::{SESSION_FILE, pid_alive, pid_of};
use ksp_base::time::{date_ms, now_ms};
use ksp_base::traits::Kinds;
use ksp_base::{Env, Object, paths};
use ksp_inventory::inventory::Inventory;
use ksp_wire::listen_status::read_listener;
use ksp_wire::log_follow::{Follower, From, Place, start_follower};
use ksp_wire::log_read::{bare, is_call};
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::data::{
    CONTROL_WAIT, FOLLOW, Project, Projects, Tally as LogTally, TargetView, ViewOptions, feed, read_projects,
    session_targets, session_view,
};
use crate::lines::{
    counts_line, hello_line, listener_line, log_line, paths_line, projects_line, record_line, remembered_line,
    unlog_line,
};
use crate::project_lines::{
    PortOf, Watched, forward_lines, items_of, labelled, out_name, project_line_of, secrets_line_of, target_lines,
};
use crate::read::{LineItem, entry_at, first_read, older_lines, place_text, session_forwards, token_dates};
use crate::rules_history::rule_lookup;
use crate::tally::{Counts, Tally, UNKNOWN_KIND, UNKNOWN_NAME, count_call, counts_of, feed_tally, rule_of};

/// How often the sessions and the listener are read, while open.
pub(crate) const SESSION: Duration = Duration::from_millis(2000);
/// The log lines kept for all projects together: at most this many, and at most this many bytes of their JSON.
pub(crate) const MAX_LINES: usize = 2000;
pub(crate) const MAX_BYTES: usize = 8 * 1024 * 1024;
/// The lines that `older` gives.
pub(crate) const OLDER_LINES: usize = 200;

pub(crate) type Now = Arc<dyn Fn() -> i64 + Send + Sync>;
pub(crate) type Live = Arc<dyn Fn(&Value) -> bool + Send + Sync>;
pub(crate) type OnChange = Box<dyn FnMut(&Arc<str>) + Send>;

#[derive(Clone)]
pub(crate) struct Options {
    pub follow: Duration,
    pub session: Duration,
    pub wait: Duration,
    pub now: Now,
    pub max_lines: usize,
    pub max_bytes: usize,
    pub live: Live,
    pub node: Option<String>,
    pub bin: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        // The program is one file, as a program file of Node: node is that file, and there is no script.
        let node = std::env::current_exe()
            .ok()
            .map(|file| file.to_string_lossy().into_owned());
        Options {
            follow: FOLLOW,
            session: SESSION,
            wait: CONTROL_WAIT,
            now: Arc::new(now_ms),
            max_lines: MAX_LINES,
            max_bytes: MAX_BYTES,
            live: Arc::new(|record| record.get("pid").and_then(pid_of).is_some_and(pid_alive)),
            node,
            bin: None,
        }
    }
}

// How far back the first read reads, for the counts.
const READ_BACK_MS: i64 = 25 * 60 * 60 * 1000;
const MAX_TOLD: usize = 1000;
// How long a flush waits after a line, so that the lines of one read go out together.
const TOGETHER: Duration = Duration::from_millis(5);

// What start told. The default project is None.
#[derive(Default)]
struct Told {
    own: Vec<Option<String>>,
    secrets: HashMap<Option<String>, Vec<Value>>,
    // None until told; a null when the store is locked.
    remembered: Option<Value>,
    stopping: bool,
}

// One log line and what is needed to take it away again.
struct Kept {
    // The line, encoded once: the picture of every tab and what waits for a tab hold this very text.
    line: Arc<str>,
    // Its place, to take it away again.
    at: String,
    bytes: usize,
    project: String,
    call_id: Option<String>,
    start: bool,
    // Its time in ms, for the sort.
    order: i64,
    // The number of its taking, which tells whether it was sent.
    seq: u64,
}

// A list of log lines, newest last.
#[derive(Default)]
struct Ring {
    items: VecDeque<Kept>,
    bytes: usize,
}

impl Ring {
    fn push(&mut self, item: Kept, options: &Options) {
        self.bytes += item.bytes;
        self.items.push_back(item);
        while self.items.len() > options.max_lines || self.bytes > options.max_bytes {
            let Some(gone) = self.items.pop_front() else {
                break;
            };
            self.bytes -= gone.bytes;
        }
    }

    // Takes the line of the call_start of a call away, and gives it.
    fn drop_start(&mut self, project: &str, call_id: &str) -> Option<Kept> {
        let at = self
            .items
            .iter()
            .rposition(|item| item.start && item.call_id.as_deref() == Some(call_id) && item.project == project)?;
        let gone = self.items.remove(at)?;
        self.bytes -= gone.bytes;
        Some(gone)
    }
}

// What of a run a line of a log changes, beside its project.
#[derive(Default)]
struct Sent {
    // The number of the last line taken, and of the last one sent.
    seq: u64,
    sent: u64,
    unlogs: Vec<Value>,
    // The counts that a call changed, by project and key.
    dirty: HashSet<(Option<String>, String)>,
}

// A project that is watched.
struct Entry {
    watched: Watched,
    // The targets of its view, by KIND LABEL:NAME: whether each runs other rules.
    live: HashMap<String, LiveTarget>,
    log_tally: LogTally,
    counts: Vec<(String, Counts)>,
    follower: Option<Follower>,
}

impl Entry {
    fn name(&self) -> Option<&str> {
        self.watched.project.name.as_deref()
    }
}

// What is read while open.
struct Run {
    id: u64,
    on_change: OnChange,
    projects: Arc<Projects>,
    watched: Vec<Entry>,
    ring: Ring,
    // Each keyed line as it was sent last, with its key, in the order of the picture.
    shown: Vec<(String, Arc<str>)>,
    sent: Sent,
    // listen.json and the dates of its token.
    listener: Value,
    tasks: Vec<tokio::task::AbortHandle>,
}

// The tasks end with the run; the followers end by their own drop, which does not wait.
impl Drop for Run {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

#[derive(Default)]
struct Inner {
    told: Told,
    names: Vec<String>,
    run: Option<Run>,
    runs: u64,
}

struct Shared {
    env: Env,
    kinds: Arc<Kinds>,
    options: Options,
    inner: Mutex<Inner>,
    // A line or a told line came: flush.
    changed: Notify,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the page reads of the files that start and `ksproxy mcp` write anyway, what start told it, and what of it may
/// leave the process. Only the lines below leave, each built field by field in lines.rs. A project is its name, `default`
/// for the default one; a kind is the label that the log uses (ssh, kube, pg, fwd); a time is a text as the files have it,
/// ms a number of ms since 1970.
///
/// - `{t:'hello', stopping}` first; again when start says it stops
/// - `{t:'projects', names, problem}` problem: the projects folder cannot be read
/// - `{t:'project', project, word, own, error, startedAt, calls, lastCall, more, targets:[{kind,name}], forwards:[name]}`
///   word one of `data::words` or null while not known; own: this start runs it; error null, `cannot read the inventory`
///   or `not valid`; calls and lastCall of this session; more: targets not listed
/// - `{t:'target', project, kind, name, description, state, since, otherRules, running, fields:[{name,value}],
///   rules:{allow,block}|null, json}` state up, down, connecting, skipped or null; json as `json_of`
/// - `{t:'forward', project, name, description, port, state}` port the local port
/// - `{t:'secrets', project, known, items:[{name, source, since, state, usedBy:[{kind,name}]}]}` state set, missing, not
///   used, or null when not known
/// - `{t:'remembered', items:[{name, since}]|null}` null: the store is locked
/// - `{t:'listener', on, addresses, tls, token:{state,created,expires}, clients:[...]}` only on when a live listener wrote
///   listen.json
/// - `{t:'paths', node, bin}` only in the picture, once, for the Full paths view of Agents
/// - `{t:'counts', project, kind, name, hours, minutes, rules}` kind `--` and name `unknown name` for calls to a name the
///   project does not know
/// - `{t:'log', project, at, ms, time, date, kind, name, target, status, color, duration, command, cut}`
/// - `{t:'unlog', project, at}` the STARTED line of a call that has ended goes
/// - `{t:'record', project, at, ...the cells, detail}` only as the answer of `record`
///
/// The picture is hello, projects, then for each project its project, target, forward and secrets lines, remembered,
/// listener, paths, the counts and the log lines, oldest first. Changes are lines of the same types: a project, target,
/// forward, secrets, remembered, listener or hello line that did not change is not sent again.
pub(crate) struct State {
    shared: Arc<Shared>,
}

impl Drop for State {
    fn drop(&mut self) {
        self.close();
    }
}

impl State {
    pub(crate) fn new(env: Env, kinds: Arc<Kinds>, options: Options) -> State {
        let shared = Shared {
            env,
            kinds,
            options,
            inner: Mutex::default(),
            changed: Notify::new(),
        };
        State {
            shared: Arc::new(shared),
        }
    }

    /// Starts to read: the projects and their logs at once, then the logs every `follow` and the sessions and the
    /// listener every `session`. Each change goes to `on_change` as a line; it must not call back into the state. It
    /// needs a runtime.
    pub(crate) fn open(&self, on_change: OnChange) {
        let shared = &self.shared;
        let mut inner = shared.lock();
        if let Some(run) = &mut inner.run {
            run.on_change = on_change;
            return;
        }
        inner.runs += 1;
        let id = inner.runs;
        let projects = read_projects(&shared.kinds, &shared.env, None);
        inner.names = names_of(&projects);
        let mut run = Run {
            id,
            on_change,
            projects: Arc::clone(&projects),
            watched: Vec::new(),
            ring: Ring::default(),
            shown: Vec::new(),
            sent: Sent::default(),
            listener: json!({"record": null, "token": null}),
            tasks: Vec::new(),
        };
        // Each project's first read goes to a ring of its own; then all are put together by time: the picture.
        let mut rings = Vec::new();
        for project in &projects.projects {
            let (entry, ring) = watch(shared, id, project, &mut run.sent);
            run.watched.push(entry);
            rings.push(ring);
        }
        merge(&mut run, rings, &shared.options);
        run.sent.sent = run.sent.seq;
        run.sent.dirty.clear();
        run.sent.unlogs.clear();
        for (key, line) in keyed(shared, &run, &inner.told, &inner.names) {
            keep(&mut run.shown, key, &line);
        }
        run.tasks
            .push(tokio::spawn(ticks(Arc::downgrade(shared), id, shared.options.session)).abort_handle());
        run.tasks
            .push(tokio::spawn(flushes(Arc::downgrade(shared))).abort_handle());
        inner.run = Some(run);
    }

    /// Stops all reading, ends every timer and drops what was read.
    pub(crate) fn close(&self) {
        let run = self.shared.lock().run.take();
        drop(run);
    }

    /// A line of start: {project}, {ended}, {secrets}, {remembered}, {stopping}; kept also while closed.
    pub(crate) fn told(&self, line: &Value) {
        let mut inner = self.shared.lock();
        let told = &mut inner.told;
        // A project name, or null and default for the default project; None for anything else.
        let project = |value: Option<&Value>| match value? {
            Value::Null => Some(None),
            Value::String(name) => Some(Some(name.clone()).filter(|name| name != PROJECT_DEFAULT)),
            _ => None,
        };
        if let Some(name) = project(line.get("project"))
            && !told.own.contains(&name)
            && told.own.len() < MAX_TOLD
        {
            told.own.push(name);
        }
        if let Some(secrets) = line.get("secrets")
            && let Some(name) = project(secrets.get("project"))
            && (told.secrets.len() < MAX_TOLD || told.secrets.contains_key(&name))
        {
            told.secrets.insert(name, told_items(secrets.get("items"), true));
        }
        if let Some(remembered) = line.get("remembered") {
            told.remembered = Some(if remembered.is_null() {
                Value::Null
            } else {
                told_items(Some(remembered), false).into()
            });
        }
        // A project of --all-projects that was left out: it is not this start's any more, so its word comes from its
        // session file, as for a project of another start.
        if let Some(name) = project(line.get("ended")) {
            told.own.retain(|own| *own != name);
            told.secrets.remove(&name);
        }
        if line.get("stopping") == Some(&Value::Bool(true)) {
            told.stopping = true;
        }
        if inner.run.is_some() {
            self.shared.changed.notify_one();
        }
    }

    /// The whole state as lines: what a new tab gets first. Empty while closed.
    pub(crate) fn picture(&self) -> Vec<Arc<str>> {
        let inner = self.shared.lock();
        let Some(run) = &inner.run else {
            return Vec::new();
        };
        let mut lines: Vec<Arc<str>> = run.shown.iter().map(|(_, line)| Arc::clone(line)).collect();
        lines.extend(count_lines(&self.shared, run, None).iter().map(encoded));
        // As of the last flush: what came since goes to every tab with the next one.
        let logs = run.ring.items.iter().filter(|item| item.seq <= run.sent.sent);
        lines.extend(logs.map(|item| Arc::clone(&item.line)));
        lines
    }

    /// The names of the projects, `default` for the default one.
    pub(crate) fn projects(&self) -> Vec<String> {
        let inner = self.shared.lock();
        let own = inner.told.own.iter().map(|name| out_name(name.as_deref()).to_owned());
        let mut names: Vec<String> = Vec::new();
        for name in inner.names.iter().cloned().chain(own) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// The kind key of the target `name` with that label of a project that is watched. A target name is used once in an
    /// inventory file, so the label and the name give the kind.
    pub(crate) fn kind_of_label(&self, project: &str, label: &str, name: &str) -> Option<String> {
        let inner = self.shared.lock();
        let wanted = Some(project).filter(|project| *project != PROJECT_DEFAULT);
        let w = inner.run.as_ref()?.watched.iter().find(|w| w.name() == wanted)?;
        let key = format!("{label}:{name}");
        let of_file = w.watched.items.iter().find(|item| item.key == key);
        match of_file.and_then(|item| w.watched.project.targets.get(item.at)) {
            Some(target) => Some(target.item.kind.clone()),
            None => w.live.get(&key).map(|live| live.kind.clone()),
        }
    }

    // The log file of a project of `projects()`.
    fn file_of(&self, project: &str) -> Option<String> {
        let own = paths::with_project(&self.shared.env, Some(project));
        paths::audit_log_path(&own).ok()
    }

    /// The OLDER_LINES log lines before a place, or None.
    pub(crate) fn older(&self, project: &str, at: &str) -> Option<Vec<Value>> {
        let name = Some(project).filter(|name| *name != PROJECT_DEFAULT);
        // The line is made for the entries that stay only: a large log has many times more.
        let found = older_lines(&self.file_of(project)?, at, OLDER_LINES, |entry, place| {
            let cells = cells_of(&self.shared.kinds, entry, name, false, false)?;
            Some(LineItem {
                line: (place, time_of(entry), cells),
                call_id: text_of(entry, "callId").map(str::to_owned),
                start: text_of(entry, "event") == Some("call_start"),
            })
        });
        let line = |(place, ms, cells)| {
            log_line(&json!({"project": project, "at": place_text(place), "ms": ms, "cells": cells}))
        };
        Some(found.ok().flatten()?.into_iter().map(line).collect())
    }

    /// The record line of the entry at a place, or None.
    pub(crate) fn record(&self, project: &str, at: &str) -> Option<Value> {
        let entry = entry_at(&self.file_of(project)?, at).ok().flatten()?;
        let shown = bare(&entry);
        let name = Some(project).filter(|name| *name != PROJECT_DEFAULT);
        let cells = cells_of(&self.shared.kinds, &shown, name, true, true)?;
        // The rule as `ksproxy log` shows it: the text of a newer line comes from the rules history of the project.
        let own = paths::with_project(&self.shared.env, Some(project));
        let finder = rule_lookup(Arc::clone(&self.shared.kinds), &own);
        let text = |kind: &str, name: &Value, v: &Value, at: &str| finder(kind, name, v, at);
        let mut entry = shown.clone();
        if let Some(rule) = rule_shown(&self.shared.kinds, &shown, Some(&text)) {
            entry.insert("rule".into(), rule.into());
        }
        Some(record_line(
            &json!({"project": project, "at": at, "cells": cells, "entry": entry}),
        ))
    }

    /// The call of the entry at a place, as a line test of the rule test sends it to start, or None for an entry that is
    /// not a call of a known kind: the kind key, the target, the call as logged, and what the line says.
    pub(crate) fn test_line(&self, project: &str, at: &str) -> Option<Value> {
        let entry = entry_at(&self.file_of(project)?, at).ok().flatten()?;
        if !(is_call(&entry) || text_of(&entry, "event") == Some("call_start")) {
            return None;
        }
        // The line of an own kind says by its tool that it is one, whatever its label.
        let tool = text_of(&entry, "tool").unwrap_or_default();
        let (key, detail_key) = match own_name_of_tool(&self.shared.kinds, tool) {
            Some(own) => (own, "command"),
            None => {
                let label = text_of(&entry, "kind")?;
                let kind = self.shared.kinds.iter().find(|kind| kind.names().label == label)?;
                (kind.names().key, kind.tool().detail_key)
            }
        };
        let input = entry.get(detail_key)?;
        let decision = if text_of(&entry, "decision") == Some("allowed") {
            "allowed"
        } else {
            "refused"
        };
        Some(json!({
            "kind": key,
            "name": text_of(&entry, "target")?,
            "input": input,
            "logged": {"decision": decision, "ruleAt": text_of(&entry, "ruleAt"), "rulesVersion": text_of(&entry, "rulesVersion")},
        }))
    }
}

fn text_of<'a>(entry: &'a Object, key: &str) -> Option<&'a str> {
    entry.get(key).and_then(Value::as_str)
}

// `Date.parse(entry.ts)`, None where it is no time.
fn time_of(entry: &Object) -> Option<i64> {
    date_ms(entry.get("ts").filter(|ts| ts.is_string())?)
}

// The cells of an entry after bare, or None for one that gives no line.
fn cells_of(kinds: &Kinds, entry: &Object, project: Option<&str>, verbose: bool, plain: bool) -> Option<Value> {
    let options = FieldOptions {
        project,
        several: true,
        verbose,
        plain,
        ..FieldOptions::default()
    };
    // `bare` copies the entry, and only an OPENING line loses a field by it.
    let opening = text_of(entry, "event") == Some("target_opening");
    let shown = if opening {
        Cow::Owned(bare(entry))
    } else {
        Cow::Borrowed(entry)
    };
    log_fields(kinds, &shown, options).map(|fields| Value::Object(fields.to_object()))
}

// The items of told secrets or remembered: only those of a good name, source and date, each picked by name.
fn told_items(list: Option<&Value>, with_source: bool) -> Vec<Value> {
    let items = list.and_then(Value::as_array).into_iter().flatten().take(MAX_TOLD);
    let item = |item: &Value| {
        let name = item.get("name")?.as_str().filter(|name| is_name(name))?;
        let source = item.get("source").and_then(Value::as_str);
        let source = source.filter(|source| ["env", "command", "store", "typed"].contains(source));
        if with_source && source.is_none() {
            return None;
        }
        // /^\d{4}-\d{2}-\d{2}/
        let day = |since: &&str| {
            let mut units = since.bytes();
            "0000-00-00".bytes().all(|want| {
                units
                    .next()
                    .is_some_and(|b| if want == b'-' { b == b'-' } else { b.is_ascii_digit() })
            })
        };
        let since = item.get("since").and_then(Value::as_str).filter(day);
        Some(json!({
            "name": name,
            "source": source.filter(|_| with_source),
            "since": since.map(|since| js::slice(since, 0, Some(32))),
        }))
    };
    items.filter_map(item).collect()
}

// /^[A-Za-z_][A-Za-z0-9_]{0,127}$/
fn is_name(name: &str) -> bool {
    let lead = name
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_');
    lead && name.len() <= 128 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn names_of(projects: &Projects) -> Vec<String> {
    let names = projects
        .projects
        .iter()
        .map(|project| out_name(project.name.as_deref()));
    names.map(str::to_owned).collect()
}

// The port forwards of the inventory of a project, with a local port.
fn forwards_of(project: &Project) -> Vec<PortOf> {
    let forwards = project.inventory().map_or(&[][..], Inventory::forwards);
    let ported = forwards.iter().filter_map(|forward| {
        Some(PortOf {
            name: forward.name.clone(),
            description: forward.description.clone(),
            local_port: forward.local_port?,
        })
    });
    ported.collect()
}

// A target of the session, as the running start has it.
struct LiveTarget {
    kind: String,
    other_rules: bool,
}

// The targets of a view or of `session_targets`, by key.
fn live_of(kinds: &Kinds, targets: &[TargetView]) -> HashMap<String, LiveTarget> {
    let live = targets.iter().map(|view| {
        (
            format!("{}:{}", labelled(kinds, &view.kind, view.own.as_ref()), view.name),
            LiveTarget {
                kind: view.kind.clone(),
                other_rules: view.other_rules,
            },
        )
    });
    live.collect()
}

// One call into the counts of its target, or of unknown name.
fn count(shared: &Shared, sent: &mut Sent, w: &mut Entry, entry: &Object, cells: &Value) {
    let target = entry
        .get("target")
        .map_or_else(|| Some("undefined".into()), js::try_to_text);
    let label = cells.get("kind").and_then(Value::as_str).unwrap_or_default();
    let known = format!("{label}:{}", target.unwrap_or_default());
    let item = w.watched.items.iter().find(|item| item.key == known);
    let key = if item.is_some() || w.live.contains_key(&known) {
        known
    } else {
        format!("{UNKNOWN_KIND}:{UNKNOWN_NAME}")
    };
    let rules = item.and_then(|item| item.settings.rules.as_ref());
    let of_file = item.and_then(|item| w.watched.project.targets.get(item.at));
    let version = of_file.and_then(|target| target_rules_id(&target.item.kind, target.item.target.as_ref()?));
    let text_at = |one: &Object| {
        let kind = &of_file?.item.kind;
        let own = paths::with_project(&shared.env, w.name());
        let part = |name: &str| one.get(name).unwrap_or(&Value::Null);
        let find = rule_lookup(Arc::clone(&shared.kinds), &own);
        find(kind, part("target"), part("rulesVersion"), text_of(one, "ruleAt")?)
    };
    let other = w.live.get(&key).is_some_and(|live| live.other_rules);
    let rule = rule_of(entry, rules, other, version.as_deref(), text_at);
    let at = w.counts.iter().position(|(known, _)| *known == key).unwrap_or_else(|| {
        w.counts.push((key.clone(), Counts::default()));
        w.counts.len() - 1
    });
    let allowed = text_of(entry, "decision") != Some("refused");
    if let Some((_, counts)) = w.counts.get_mut(at)
        && count_call(counts, time_of(entry), allowed, &rule, (shared.options.now)())
    {
        sent.dirty.insert((w.name().map(str::to_owned), key));
    }
}

// One entry of the log of a watched project, at its place: into the tally, the counts and the lines kept.
fn take(shared: &Shared, sent: &mut Sent, w: &mut Entry, entry: &Object, place: Place, ring: &mut Ring) {
    feed(&mut w.log_tally, entry);
    let cells = cells_of(&shared.kinds, entry, w.name(), false, false);
    let kind = cells.as_ref().and_then(|cells| cells.get("kind")?.as_str());
    feed_tally(&mut w.watched.tally, entry, kind);
    let Some(cells) = cells else {
        return;
    };
    if is_call(entry) && cells.get("status").is_none_or(|status| status != "STARTED") {
        count(shared, sent, w, entry, &cells);
    }
    let project = out_name(w.name()).to_owned();
    let ms = time_of(entry);
    let at = place_text(place);
    let line = encoded(&log_line(
        &json!({"project": project, "at": at, "ms": ms, "cells": cells}),
    ));
    sent.seq += 1;
    let item = Kept {
        // As Node, which limits the characters of the lines.
        bytes: js::len(&line),
        line,
        at,
        call_id: text_of(entry, "callId").map(str::to_owned),
        start: text_of(entry, "event") == Some("call_start"),
        order: ms.unwrap_or(0),
        seq: sent.seq,
        project,
    };
    if let Some(id) = item.call_id.as_deref().filter(|_| !item.start)
        && let Some(gone) = ring.drop_start(&item.project, id)
        // Only a line that was sent is taken away on the page.
        && gone.seq <= sent.sent
    {
        sent.unlogs
            .push(unlog_line(&json!({"project": gone.project, "at": gone.at})));
    }
    ring.push(item, &shared.options);
}

// Begins to watch a project: its tallies and counts, a first read of its log into a ring of its own, then a follower from
// where it ended. The targets of a running session are read first, so that the first read counts the calls of a target
// that only the session has, with the rules of the session.
fn watch(shared: &Arc<Shared>, run: u64, project: &Arc<Project>, sent: &mut Sent) -> (Entry, Ring) {
    let targets = session_targets(&shared.kinds, &shared.env, project);
    let mut w = Entry {
        watched: Watched {
            project: Arc::clone(project),
            items: items_of(&shared.kinds, project),
            forwards: forwards_of(project),
            tally: Tally::default(),
            view: None,
            session: None,
        },
        live: live_of(&shared.kinds, &targets),
        log_tally: LogTally::default(),
        counts: Vec::new(),
        follower: None,
    };
    let mut ring = Ring::default();
    let since = (shared.options.now)() - READ_BACK_MS;
    let from = first_read(&project.log_file, since as f64, |entry, place| {
        take(shared, sent, &mut w, &entry, place, &mut ring);
    });
    let (weak, name) = (Arc::downgrade(shared), project.name.clone());
    let on_entry = move |entry: Value, place: Place| {
        let (Some(shared), Value::Object(entry)) = (weak.upgrade(), entry) else {
            return;
        };
        let mut inner = shared.lock();
        let Some(r) = inner.run.as_mut().filter(|r| r.id == run) else {
            return;
        };
        if let Some(w) = r.watched.iter_mut().find(|w| w.name() == name.as_deref()) {
            take(&shared, &mut r.sent, w, &entry, place, &mut r.ring);
            shared.changed.notify_one();
        }
    };
    let from = from.unwrap_or(From::Offset(0));
    // Without a thread for it the log is not followed; what was read stays.
    w.follower = start_follower(&project.log_file, on_entry, from, shared.options.follow, None).ok();
    (w, ring)
}

// Puts the rings of first reads into the ring of the run, by time: only the lines that stay are kept, and sent.
fn merge(run: &mut Run, rings: Vec<Ring>, options: &Options) {
    let before = std::mem::take(&mut run.ring);
    let mut all: Vec<Kept> = std::iter::once(before)
        .chain(rings)
        .flat_map(|ring| ring.items)
        .collect();
    all.sort_by_key(|item| item.order);
    for item in all {
        run.ring.push(item, options);
    }
}

// The projects again: a new or changed file is taken, a new project watched, one that is gone no longer.
fn sync_projects(shared: &Arc<Shared>, run: &mut Run, names: &mut Vec<String>) {
    let read = read_projects(&shared.kinds, &shared.env, Some(&run.projects));
    if Arc::ptr_eq(&read, &run.projects) {
        return;
    }
    run.projects = Arc::clone(&read);
    let mut before = std::mem::take(&mut run.watched);
    let mut rings = Vec::new();
    // In the order of the inventory files.
    for project in &read.projects {
        let Some(at) = before.iter().position(|w| w.name() == project.name.as_deref()) else {
            let (entry, ring) = watch(shared, run.id, project, &mut run.sent);
            run.watched.push(entry);
            rings.push(ring);
            continue;
        };
        let mut entry = before.remove(at);
        if !Arc::ptr_eq(&entry.watched.project, project) {
            entry.watched.project = Arc::clone(project);
            entry.watched.items = items_of(&shared.kinds, project);
            entry.watched.forwards = forwards_of(project);
        }
        run.watched.push(entry);
    }
    // What is left is gone: its follower ends with it.
    drop(before);
    if !rings.is_empty() {
        merge(run, rings, &shared.options);
    }
    *names = names_of(&read);
}

// The lines of the projects, of start and of the listener, by key, in the order of the picture.
fn keyed(shared: &Shared, run: &Run, told: &Told, names: &[String]) -> Vec<(String, Value)> {
    let problem = run.projects.problem.is_some();
    let mut out = vec![
        ("hello".to_owned(), hello_line(&json!({"stopping": told.stopping}))),
        (
            "projects".to_owned(),
            projects_line(&json!({"names": names, "problem": problem})),
        ),
    ];
    for entry in &run.watched {
        let w = &entry.watched;
        let name = w.project.name.clone();
        let own = told.own.contains(&name);
        let targets = target_lines(&shared.kinds, w);
        let p = out_name(name.as_deref());
        out.push((format!("project {p}"), project_line_of(w, own, &targets)));
        for target in targets {
            let part = |key: &str| target[key].as_str().unwrap_or_default();
            out.push((format!("target {p} {}:{}", part("kind"), part("name")), target));
        }
        for forward in forward_lines(w) {
            out.push((
                format!("forward {p} {}", forward["name"].as_str().unwrap_or_default()),
                forward,
            ));
        }
        let secrets = told.secrets.get(&name).map(Vec::as_slice);
        out.push((format!("secrets {p}"), secrets_line_of(&shared.kinds, w, own, secrets)));
    }
    if let Some(remembered) = &told.remembered {
        out.push(("remembered".to_owned(), remembered_line(&json!({"items": remembered}))));
    }
    out.push(("listener".to_owned(), listener_line(&run.listener)));
    let paths = json!({"node": shared.options.node, "bin": shared.options.bin});
    out.push(("paths".to_owned(), paths_line(&paths)));
    out
}

// The counts lines of every target with a call, or of those of `only`.
fn count_lines(shared: &Shared, run: &Run, only: Option<&HashSet<(Option<String>, String)>>) -> Vec<Value> {
    let mut lines = Vec::new();
    for w in &run.watched {
        for (key, counts) in &w.counts {
            let project = w.name().map(str::to_owned);
            if only.is_some_and(|only| !only.contains(&(project, key.clone()))) {
                continue;
            }
            let (kind, name) = key.split_once(':').unwrap_or((key, ""));
            let mut line = counts_of(counts, (shared.options.now)());
            line["project"] = out_name(w.name()).into();
            line["kind"] = kind.into();
            line["name"] = name.into();
            lines.push(counts_line(&line));
        }
    }
    lines
}

// A line as it goes out, without its end.
fn encoded(line: &Value) -> Arc<str> {
    js::stringify(line).into()
}

// Keeps a keyed line in its place, a new one at the end; gives it when it is not what was there.
fn keep(shown: &mut Vec<(String, Arc<str>)>, key: String, line: &Value) -> Option<Arc<str>> {
    let line = encoded(line);
    match shown.iter_mut().find(|(known, _)| *known == key) {
        Some((_, kept)) if *kept == line => return None,
        Some((_, kept)) => *kept = Arc::clone(&line),
        None => shown.push((key, Arc::clone(&line))),
    }
    Some(line)
}

// What changed since the last time: each keyed line that is new, then the counts that a call changed, the lines to take
// away, and the log lines kept that were not sent yet; all to on_change together.
fn flush(shared: &Shared, inner: &mut Inner) {
    let Inner { told, names, run, .. } = inner;
    let Some(run) = run else {
        return;
    };
    // Made first: what panics here leaves everything to the next flush.
    let lines = keyed(shared, run, told, names);
    let counts = count_lines(shared, run, Some(&run.sent.dirty));
    let mut seen = HashSet::new();
    let mut changes = Vec::new();
    for (key, line) in lines {
        if let Some(line) = keep(&mut run.shown, key.clone(), &line) {
            changes.push(line);
        }
        seen.insert(key);
    }
    run.shown.retain(|(key, _)| seen.contains(key));
    changes.extend(counts.iter().map(encoded));
    changes.extend(run.sent.unlogs.drain(..).map(|line| encoded(&line)));
    let new = run.ring.items.iter().filter(|item| item.seq > run.sent.sent);
    changes.extend(new.map(|item| Arc::clone(&item.line)));
    run.sent.dirty.clear();
    run.sent.sent = run.sent.seq;
    for line in &changes {
        (run.on_change)(line);
    }
}

// A panic of one read or one change loses that alone; the next one is tried again.
fn guarded(work: impl FnOnce()) {
    catch_unwind(AssertUnwindSafe(work)).ok();
}

// Flushes once what is under way has been read: the follower gives its lines one by one.
async fn flushes(shared: Weak<Shared>) {
    loop {
        let Some(changed) = shared.upgrade() else {
            return;
        };
        changed.changed.notified().await;
        tokio::time::sleep(TOGETHER).await;
        guarded(|| flush(&changed, &mut changed.lock()));
    }
}

// The sessions and the listener, at once and then every `every`.
async fn ticks(shared: Weak<Shared>, run: u64, every: Duration) {
    let mut timer = tokio::time::interval(every);
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        timer.tick().await;
        let Some(shared) = shared.upgrade() else {
            return;
        };
        tick(&shared, run).await;
    }
}

// Each project's view, the port forwards of a running session, listen.json and the dates of the token. The control socket
// of a project of this start is never asked, that of another one only when its session.json changed.
async fn tick(shared: &Arc<Shared>, run: u64) {
    let mut work = Vec::new();
    let mut here = HashSet::new();
    guarded(|| {
        let mut inner = shared.lock();
        let Inner {
            told, names, run: open, ..
        } = &mut *inner;
        let Some(open) = open.as_mut().filter(|open| open.id == run) else {
            return;
        };
        sync_projects(shared, open, names);
        here = told.own.iter().cloned().collect();
        let projects = open.watched.iter().map(|w| {
            let watched = &w.watched;
            (Arc::clone(&watched.project), w.log_tally.clone(), watched.view.clone())
        });
        work = projects.collect();
    });
    for (project, tally, last) in work {
        let options = ViewOptions {
            here: here.clone(),
            last: last.as_deref(),
            wait: shared.options.wait,
            ask_once: true,
            tally: Some(&tally),
        };
        let view = session_view(&shared.kinds, &shared.env, &project, options).await;
        guarded(|| {
            let mut inner = shared.lock();
            let Some(open) = inner.run.as_mut().filter(|open| open.id == run) else {
                return;
            };
            let Some(w) = open.watched.iter_mut().find(|w| w.name() == project.name.as_deref()) else {
                return;
            };
            w.live = live_of(&shared.kinds, &view.targets);
            let own = paths::with_project(&shared.env, project.name.as_deref());
            let file = paths::session_dir(&own)
                .ok()
                .map(|dir| path::join(&[&dir, SESSION_FILE]));
            w.watched.session = file
                .filter(|_| view.pid.is_some())
                .and_then(|file| session_forwards(&file, w.watched.session.as_ref()));
            w.watched.view = Some(Arc::new(view));
        });
    }
    guarded(|| {
        let live = |record: &Value| (shared.options.live)(record);
        let record = read_listener(&shared.env, live);
        let token = record.as_ref().map(|_| {
            let dates = token_dates(&shared.env, (shared.options.now)());
            json!({"state": dates.state, "created": dates.created, "expires": dates.expires})
        });
        let mut inner = shared.lock();
        let Some(open) = inner.run.as_mut().filter(|open| open.id == run) else {
            return;
        };
        open.listener = json!({"record": record, "token": token});
        flush(shared, &mut inner);
    });
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
