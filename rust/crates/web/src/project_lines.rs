//! src/web/project-lines.js: the lines of one project for the web page, from what the state holds of it (a `Watched`) and
//! what start told: never from a raw entry of a file. Settings, rules and the JSON view come only from fields.rs, the
//! state of a target from session.json or the lines of the log, never a reason.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ksp_base::Object;
use ksp_base::audit::PORT_KIND;
use ksp_base::paths::PROJECT_DEFAULT;
use ksp_base::refs::{is_secret_ref, secret_name_of};
use ksp_base::traits::Kinds;
use ksp_inventory::inventory::Inventory;
use ksp_inventory::portforward::FORWARD_KEY;
use serde_json::{Value, json};

use crate::data::{Own, Project, Target, TargetView, View, words};
use crate::fields::{fields_of, json_of, rules_of};
use crate::lines::{forward_line, project_line, secrets_line, target_line};
use crate::read::Forwards;
use crate::tally::Tally;

/// The text of a project whose inventory file cannot be read, and of one that is not valid.
pub(crate) const CANNOT_READ: &str = "cannot read the inventory";
pub(crate) const NOT_VALID: &str = "not valid";
// The state of a secret.
const SECRET_SET: &str = "set";
const SECRET_MISSING: &str = "missing";
const SECRET_NOT_USED: &str = "not used";

/// What `fields_of`, `rules_of` and `json_of` give for a target.
pub(crate) struct Settings {
    pub fields: Value,
    pub rules: Option<crate::fields::RuleLines>,
    pub json: Value,
}

/// A target of the inventory of a watched project.
pub(crate) struct WatchedItem {
    /// KIND LABEL:NAME.
    pub key: String,
    /// Its place in the targets of the project.
    pub at: usize,
    pub settings: Settings,
}

/// A port forward of the inventory with a local port: name, description and port only.
pub(crate) struct PortOf {
    pub name: String,
    pub description: String,
    pub local_port: u16,
}

/// What the state holds of one project.
pub(crate) struct Watched {
    pub project: Arc<Project>,
    pub items: Vec<WatchedItem>,
    pub forwards: Vec<PortOf>,
    pub tally: Tally,
    pub view: Option<Arc<View>>,
    pub session: Option<Arc<Forwards>>,
}

// `a.localeCompare(b)` for the names of secrets, which are letters, digits and "_": "_" before the digits and those
// before the letters, without regard to case; of two that differ in case alone, the small letter comes first.
fn compare_names(a: &str, b: &str) -> Ordering {
    let primary = |c: char| match c {
        '_' => (0, 0),
        '0'..='9' => (2, u32::from(c)),
        c if c.is_alphabetic() => (3, u32::from(c.to_ascii_lowercase())),
        c => (1, u32::from(c)),
    };
    let first = a.chars().map(primary).cmp(b.chars().map(primary));
    let case = || a.chars().map(char::is_uppercase).cmp(b.chars().map(char::is_uppercase));
    first.then_with(case).then_with(|| a.cmp(b))
}

pub(crate) fn out_name(name: Option<&str>) -> &str {
    name.unwrap_or(PROJECT_DEFAULT)
}

/// The label of the kind of a key; the key itself for one that this version does not know, which no target here has.
pub(crate) fn label_of<'a>(kinds: &'a Kinds, key: &'a str) -> &'a str {
    kinds.by_key(key).map_or(key, |kind| kind.names().label)
}

/// The label of the kind of a target or a view of one (`labelOf`): that of an own kind is on it.
pub(crate) fn labelled<'a>(kinds: &'a Kinds, key: &'a str, own: Option<&'a Own>) -> &'a str {
    own.map_or_else(|| label_of(kinds, key), |own| own.label.as_str())
}

/// The text of the error of a project: the error itself can name a path or a value of the file.
pub(crate) fn error_text(error: Option<&str>) -> Option<&'static str> {
    let error = error?;
    let unread = error.starts_with("cannot read inventory ") || error.starts_with("inventory not found");
    Some(if unread { CANNOT_READ } else { NOT_VALID })
}

/// The targets of the inventory of a project, by KIND LABEL:NAME, with what the page shows of each; a raw entry without a
/// name is left out. Of two of one key the later counts, in the place of the first.
pub(crate) fn items_of(kinds: &Kinds, project: &Project) -> Vec<WatchedItem> {
    let mut items: Vec<WatchedItem> = Vec::new();
    for (at, target) in project.targets.iter().enumerate() {
        let Some(name) = &target.name else {
            continue;
        };
        let fields = fields_of(&target.item);
        let fields = fields
            .into_iter()
            .map(|row| json!({"name": row.name, "value": row.value}));
        // The entry as the file has it; the raw entry of a file that is not valid; else the validated target.
        let written = target.written().map(|written| Value::Object(written.clone()));
        let settings = Settings {
            fields: Value::Array(fields.collect()),
            rules: rules_of(&target.item),
            json: json_of(&target.item, written.as_ref()),
        };
        let key = format!("{}:{name}", labelled(kinds, &target.item.kind, target.own.as_ref()));
        match items.iter_mut().find(|item| item.key == key) {
            Some(item) => *item = WatchedItem { key, at, settings },
            None => items.push(WatchedItem { key, at, settings }),
        }
    }
    items
}

// How the state of a target is known: from session.json while the session runs, from the lines of the log while it opens
// (here, or elsewhere) and has no session.json yet, else not at all.
struct Sources<'a> {
    view: Option<&'a View>,
    runs: bool,
    from_log: bool,
    running: bool,
}

fn sources_of(w: &Watched) -> Sources<'_> {
    let view = w.view.as_deref();
    let word = view.map_or("", |view| view.word);
    let runs = view.is_some_and(|view| view.pid.is_some());
    Sources {
        view,
        runs,
        from_log: !runs && (word == words::HERE || word == words::OPENING),
        running: [words::HERE, words::ELSEWHERE, words::NO_REQUESTS, words::CLOSING].contains(&word),
    }
}

// The state of one target or port and its time: since is the ts of its last line when that line gave this state, else the
// start of the session.
fn state_of(w: &Watched, key: &str, from_file: Option<&str>, src: &Sources) -> (Value, Value) {
    let line = w.tally.states.get(key);
    let line_state = line.and_then(|line| line.get("state")?.as_str());
    let state = if src.runs {
        from_file
    } else {
        line_state.filter(|_| src.from_log)
    };
    let since = line
        .filter(|_| line_state == state)
        .and_then(|line| line.get("at")?.as_str());
    let started = src.view.and_then(|view| view.started_at.as_deref());
    let since = since.or_else(|| started.filter(|_| state.is_some() && src.runs));
    (state.into(), since.into())
}

/// The target lines of a watched project: each target of its inventory, then each of the session that the file has not.
pub(crate) fn target_lines(kinds: &Kinds, w: &Watched) -> Vec<Value> {
    let src = sources_of(w);
    let mut live: Vec<(String, &TargetView)> = Vec::new();
    for view in src.view.iter().flat_map(|view| &view.targets) {
        let key = format!("{}:{}", labelled(kinds, &view.kind, view.own.as_ref()), view.name);
        match live.iter_mut().find(|(known, _)| *known == key) {
            Some(kept) => kept.1 = view,
            None => live.push((key, view)),
        }
    }
    let mut running: HashMap<&str, u64> = HashMap::new();
    if src.running {
        for call in w.tally.running.values() {
            if let Some(key) = call.get("key").and_then(Value::as_str) {
                *running.entry(key).or_default() += 1;
            }
        }
    }
    let project = out_name(w.project.name.as_deref());
    let line_of = |key: &str, kind: &str, name: &str, item: Option<(&WatchedItem, &Target)>| {
        let shown = live.iter().find(|(known, _)| known == key).map(|(_, view)| *view);
        let (state, since) = state_of(w, key, shown.map(|view| view.state), &src);
        let none = json!([]);
        let fields = item.map_or(&none, |(item, _)| &item.settings.fields);
        let description = item.filter(|(_, target)| target.item.target.is_some()).and_then(|_| {
            let rows = fields.as_array()?.iter();
            rows.filter(|row| row["name"] == "description")
                .map(|row| row["value"].clone())
                .next()
        });
        let rules = item.and_then(|(item, _)| item.settings.rules.as_ref());
        // As Node: the base of the target of the file, else that of the session.
        let own = match item {
            Some((_, target)) => target.own.as_ref(),
            None => shown.and_then(|view| view.own.as_ref()),
        };
        let mut line = json!({
            "project": project,
            "kind": kind,
            "name": name,
            "description": description,
            "state": state,
            "since": since,
            "otherRules": shown.is_some_and(|view| view.other_rules),
            "running": running.get(key).copied().unwrap_or(0),
            "fields": fields,
            "rules": rules.map(|rules| json!({"allow": rules.allow, "block": rules.block})),
            "json": item.map(|(item, _)| &item.settings.json),
        });
        if let Some(own) = own {
            line["like"] = label_of(kinds, &own.base).into();
        }
        target_line(&line)
    };
    let mut lines = Vec::new();
    for item in &w.items {
        let Some(target) = w.project.targets.get(item.at) else {
            continue;
        };
        let name = target.name.as_deref().unwrap_or_default();
        lines.push(line_of(
            &item.key,
            labelled(kinds, &target.item.kind, target.own.as_ref()),
            name,
            Some((item, target)),
        ));
    }
    for (key, view) in &live {
        if !w.items.iter().any(|item| item.key == *key) {
            let label = labelled(kinds, &view.kind, view.own.as_ref());
            lines.push(line_of(key, label, &view.name, None));
        }
    }
    lines
}

/// The forward lines of a watched project: the port forwards of its inventory that have a local port.
pub(crate) fn forward_lines(w: &Watched) -> Vec<Value> {
    let src = sources_of(w);
    let lines = w.forwards.iter().map(|port| {
        let key = format!("{PORT_KIND}:{}", port.name);
        let states = w.session.iter().flat_map(|session| &session.states);
        let from_file = states
            .filter(|(name, _)| *name == port.name)
            .map(|(_, state)| *state)
            .next();
        let (state, _) = state_of(w, &key, from_file, &src);
        forward_line(&json!({
            "project": out_name(w.project.name.as_deref()),
            "name": port.name,
            "description": port.description,
            "port": port.local_port,
            "state": state,
        }))
    });
    lines.collect()
}

/// The project line of a watched project, with the list of its target lines.
pub(crate) fn project_line_of(w: &Watched, own: bool, targets: &[Value]) -> Value {
    let view = w.view.as_deref();
    let targets: Vec<Value> = targets
        .iter()
        .map(|target| json!({"kind": target["kind"], "name": target["name"]}))
        .collect();
    project_line(&json!({
        "project": out_name(w.project.name.as_deref()),
        "word": view.map(|view| view.word),
        "own": own,
        "error": error_text(w.project.error.as_deref()),
        "startedAt": view.and_then(|view| view.started_at.as_deref()),
        "calls": view.map_or(0, |view| view.calls),
        "lastCall": view.and_then(|view| view.last_call.as_deref()),
        "more": view.map_or(0, |view| view.more_targets),
        "targets": targets,
        "forwards": w.forwards.iter().map(|port| port.name.as_str()).collect::<Vec<_>>(),
    }))
}

// A saved password, or a file from a source, of a connection: the name, the label of the kind and the name of the target
// or port forward that uses it, and whether it gives a whole file.
struct RoutePassword {
    reference: String,
    kind: String,
    by: String,
    whole: bool,
}

// The saved passwords of the connections that `Kind::secrets` does not name: the tunnel of a service target and the route
// of a target or port forward through an ssh server, and the tunnel of a new cluster of the port forwards, used by the
// entries that go through it. Names and pairs only: never a host, a jump or a file.
fn route_passwords(kinds: &Kinds, inventory: &Inventory, w: &Watched) -> Vec<RoutePassword> {
    let mut found = Vec::new();
    let mut take = |way: Option<&Object>, kind: &str, by: &str| {
        let Some(way) = way else {
            return;
        };
        let mut add = |reference: &str, whole: bool| {
            found.push(RoutePassword {
                reference: reference.to_owned(),
                kind: kind.to_owned(),
                by: by.to_owned(),
                whole,
            });
        };
        if let Some(password) = way.get("passwordEnv").and_then(Value::as_str) {
            add(password, false);
        }
        for file in ["identityFile", "kubeconfig"].iter().filter_map(|key| way.get(*key)) {
            if let Some(reference) = file.as_str().filter(|_| is_secret_ref(file)) {
                add(reference, true);
            }
        }
    };
    for item in &w.items {
        let Some(target) = w.project.targets.get(item.at) else {
            continue;
        };
        let name = target.name.as_deref().unwrap_or_default();
        take(
            inventory.route(&target.item.kind, name),
            labelled(kinds, &target.item.kind, target.own.as_ref()),
            name,
        );
    }
    let entries = inventory.forwards();
    for entry in entries {
        take(inventory.route(FORWARD_KEY, &entry.name), PORT_KIND, &entry.name);
    }
    for cluster in inventory.new_clusters() {
        let Some(new) = inventory.forward_cluster(cluster) else {
            continue;
        };
        let mut kubeconfig = Object::new();
        if let Some(file) = new.get("kubeconfig") {
            kubeconfig.insert("kubeconfig".into(), file.clone());
        }
        for entry in entries.iter().filter(|entry| entry.cluster.as_deref() == Some(cluster)) {
            take(new.get("tunnel").and_then(Value::as_object), PORT_KIND, &entry.name);
            take(Some(&kubeconfig), PORT_KIND, &entry.name);
        }
    }
    found
}

// One secret as it is put together.
#[derive(Default)]
struct Secret<'a> {
    used_by: Vec<Value>,
    told: Option<&'a Value>,
    // How the name is read: a variable of "from": "env", or anything else.
    env: bool,
    other: bool,
    // It gives a whole file.
    whole: bool,
}

fn secret<'a, 'b>(
    secrets: &'b mut Vec<(String, Secret<'a>)>,
    name: &str,
    reference: Option<&str>,
    whole: bool,
) -> Option<&'b mut Secret<'a>> {
    let at = secrets.iter().position(|(known, _)| known == name).unwrap_or_else(|| {
        secrets.push((name.to_owned(), Secret::default()));
        secrets.len() - 1
    });
    let item = &mut secrets.get_mut(at)?.1;
    if let Some(reference) = reference {
        if reference.starts_with("env ") {
            item.env = true;
        } else {
            item.other = true;
        }
    }
    item.whole |= whole;
    Some(item)
}

/// The secrets of a watched project: the names that its targets read, with the targets that use each; those that start
/// told, with their source and date; and those that a line of the log says are not set. `own`: start told that this
/// project runs here; only then are source, date and set known.
pub(crate) fn secrets_line_of(kinds: &Kinds, w: &Watched, own: bool, told: Option<&[Value]>) -> Value {
    let mut secrets: Vec<(String, Secret)> = Vec::new();
    for item in &w.items {
        let Some((target, fields)) = w
            .project
            .targets
            .get(item.at)
            .and_then(|t| Some((t, t.item.target.as_ref()?)))
        else {
            continue;
        };
        let Some(kind) = kinds.by_key(target.item.base.as_deref().unwrap_or(&target.item.kind)) else {
            continue;
        };
        let used = kind.secrets(fields);
        let name = target.name.as_deref().unwrap_or_default();
        // A user-name variable holds no secret: start leaves it out of the pipe.
        for reference in used.env.iter().filter(|one| !used.users.contains(one)) {
            // A source of credentials that names no variable (a file, a command of bash) is no secret by name.
            let Some(secret_name) = secret_name_of(reference) else {
                continue;
            };
            let files = ["identityFile", "kubeconfig", "clientConfig"]
                .iter()
                .filter_map(|key| fields.get(*key));
            let tunnel = fields.get("tunnel").and_then(|tunnel| tunnel.get("identityFile"));
            let whole = files.chain(tunnel).any(|file| file == reference.as_str());
            if let Some(item) = secret(&mut secrets, secret_name, Some(reference), whole) {
                item.used_by
                    .push(json!({"kind": labelled(kinds, &target.item.kind, target.own.as_ref()), "name": name}));
            }
        }
    }
    if let Some(inventory) = w.project.inventory() {
        for password in route_passwords(kinds, inventory, w) {
            let Some(name) = secret_name_of(&password.reference) else {
                continue;
            };
            if let Some(item) = secret(&mut secrets, name, Some(&password.reference), password.whole) {
                item.used_by.push(json!({"kind": password.kind, "name": password.by}));
            }
        }
    }
    for one in told.into_iter().flatten() {
        let name = one.get("name").and_then(Value::as_str);
        if let Some(item) = name.and_then(|name| secret(&mut secrets, name, None, false)) {
            item.told = Some(one);
        }
    }
    let mut missing = HashSet::new();
    for text in w.tally.missing.values().filter_map(Value::as_str) {
        let (reference, whole) = text.strip_prefix("file ").map_or((text, false), |name| (name, true));
        if let Some(name) = secret_name_of(reference) {
            missing.insert(name.to_owned());
            secret(&mut secrets, name, Some(reference), whole);
        }
    }
    secrets.sort_by(|(a, _), (b, _)| compare_names(a, b));
    let items: Vec<Value> = secrets
        .into_iter()
        .map(|(name, item)| {
            let state = if missing.contains(&name) {
                Some(SECRET_MISSING)
            } else if own {
                Some(if item.told.is_some() {
                    SECRET_SET
                } else {
                    SECRET_NOT_USED
                })
            } else {
                None
            };
            let told = |key: &str| item.told.and_then(|told| told.get(key).cloned());
            json!({
                "name": name,
                // Only a variable of env: the store cannot give it.
                "env": item.env && !item.other,
                // A whole file: set with --from-file.
                "file": item.whole,
                "source": told("source"),
                "since": told("since"),
                "state": state,
                "usedBy": item.used_by,
            })
        })
        .collect();
    secrets_line(&json!({"project": out_name(w.project.name.as_deref()), "known": own, "items": items}))
}

#[cfg(test)]
#[path = "project_lines_tests.rs"]
mod tests;
