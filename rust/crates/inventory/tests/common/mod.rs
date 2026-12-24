//! The stand-ins for the kinds, which give back what the kinds of Node answered (cases/make.mjs), and the outcome of an
//! inventory in the words of the JavaScript.

#![allow(dead_code)] // each test program uses a part of this

use ksp_base::checks::{Checked, InventoryError};
use ksp_base::traits::{
    Boxed, Decided, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, RecordCtx, Secrets, Tool, TunnelWay, ValidateCtx,
};
use ksp_base::{Env, Object, js, stand_ins};
use ksp_inventory::inventory::Inventory;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader};
use std::sync::{Arc, Mutex, PoisonError};

/// The calls of one case and their answers, by kind, function and arguments.
#[derive(Default)]
pub struct Recorded {
    calls: Mutex<HashMap<String, Value>>,
    /// The calls that the recording does not know.
    pub unknown: Mutex<Vec<String>>,
}

fn key(kind: &str, function: &str, arguments: &str) -> String {
    format!("{kind} {function} {arguments}")
}

impl Recorded {
    pub fn load(&self, calls: &Value) {
        let mut known = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        known.clear();
        self.unknown.lock().unwrap_or_else(PoisonError::into_inner).clear();
        for call in calls.as_array().expect("the calls") {
            let text = |field: &str| call[field].as_str().expect("a text");
            // Half a surrogate pair, which Node asked about, is U+FFFD where Rust reads it (`js::parse_lossy`).
            let arguments = js::parse_lossy(text("a")).map(|a| js::stringify(&a));
            let arguments = arguments.unwrap_or_else(|_| text("a").to_owned());
            known.insert(key(text("k"), text("f"), &arguments), call.clone());
        }
    }

    // A call that is not known fails the case: there is no default to give.
    fn answer(&self, kind: &str, function: &str, arguments: &Value) -> Option<Value> {
        let asked = key(kind, function, &js::stringify(arguments));
        let found = self
            .calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&asked)
            .cloned();
        if found.is_none() {
            self.unknown.lock().unwrap_or_else(PoisonError::into_inner).push(asked);
        }
        found
    }
}

struct StandIn {
    names: &'static Names,
    // A kind of the owner: its base is the command kind.
    own: bool,
    base: Arc<dyn Kind>,
    attrs: Value,
    recorded: Arc<Recorded>,
}

impl StandIn {
    fn has(&self, function: &str) -> bool {
        self.attrs[function] == true
    }

    fn ask(&self, function: &str, arguments: Value) -> Option<Value> {
        self.recorded.answer(self.names.key, function, &arguments)
    }
}

fn objects(value: &Value) -> Vec<Object> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .cloned()
        .collect()
}

fn texts(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn values(objects: &[Object]) -> Value {
    objects.iter().cloned().map(Value::Object).collect()
}

impl Kind for StandIn {
    fn names(&self) -> &'static Names {
        self.names
    }
    fn base_key(&self) -> &'static str {
        if self.own { "command" } else { self.names.key }
    }
    fn own_kind(&self, name: &str, label: Option<&str>, _: Option<&str>, _: &Object) -> Option<Arc<dyn Kind>> {
        let key = ksp_base::own::intern(name);
        let label = label.map_or_else(|| ksp_base::own::default_label(name), str::to_owned);
        let names = Names {
            key,
            flag: None,
            label: ksp_base::own::intern(&label),
            word: key,
            noun: key,
            count_noun: key,
        };
        Some(Arc::new(StandIn {
            names: Box::leak(Box::new(names)),
            own: true,
            base: self.base.clone(),
            attrs: self.attrs.clone(),
            recorded: self.recorded.clone(),
        }))
    }
    fn tool(&self) -> &'static Tool {
        self.base.tool()
    }
    fn definition(&self) -> Value {
        self.base.definition()
    }
    fn tool_bullet(&self) -> &'static str {
        ""
    }
    fn brokered(&self) -> bool {
        self.has("brokered")
    }
    fn tunnel_way(&self) -> TunnelWay {
        match self.attrs["way"].as_str() {
            Some("streams") => TunnelWay::Streams,
            Some("listener") => TunnelWay::Listener,
            Some("runs") => TunnelWay::Runs,
            _ => TunnelWay::None,
        }
    }
    fn sample(&self) -> Vec<Object> {
        objects(&self.attrs["sample"])
    }
    fn free_sample(&self, taken: &BTreeSet<u16>) -> Option<Vec<Object>> {
        if !self.has("free") {
            return None;
        }
        let answer = self.ask("freeSample", json!([taken]))?;
        Some(objects(&answer["r"]))
    }
    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        let seen: Vec<u16> = ctx.seen_ports.iter().copied().collect();
        let Some(answer) = self.ask("validate", json!([entry, place, ctx.reviewers, seen])) else {
            return Err(InventoryError(format!("{place}: a call that is not recorded")));
        };
        for port in answer["added"].as_array().into_iter().flatten() {
            ctx.seen_ports
                .extend(port.as_u64().and_then(|port| u16::try_from(port).ok()));
        }
        match answer.get("e").and_then(Value::as_str) {
            Some(error) => Err(InventoryError(error.to_owned())),
            None => Ok(answer["r"].as_object().cloned().unwrap_or_default()),
        }
    }
    fn secrets(&self, target: &Object) -> Secrets {
        if !self.has("secrets") {
            return Secrets::default();
        }
        let answer = self.ask("secrets", json!([target])).unwrap_or_default();
        Secrets {
            env: texts(&answer["r"]["env"]),
            files: texts(&answer["r"]["files"]),
            users: texts(&answer["r"]["users"]),
            optional_at_reconnect: texts(&answer["r"]["optionalAtReconnect"]),
        }
    }
    fn ports(&self, entries: &[Object]) -> Option<Vec<i64>> {
        if !self.has("ports") {
            return None;
        }
        // Asked whether the kind has ports: no entry has none.
        if entries.is_empty() {
            return Some(Vec::new());
        }
        let answer = self.ask("ports", json!([values(entries)])).unwrap_or_default();
        Some(
            answer["r"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_i64)
                .collect(),
        )
    }
    fn secret_files(&self, entries: &[Object]) -> Vec<String> {
        if !self.has("secretFiles") {
            return Vec::new();
        }
        let answer = self.ask("secretFiles", json!([values(entries)])).unwrap_or_default();
        texts(&answer["r"])
    }
    fn tunnel_to(&self, target: &Object, _secrets: &Env) -> Result<String, String> {
        let answer = self.ask("tunnelTo", json!([target])).unwrap_or_default();
        answer["r"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "no address".into())
    }
    fn tunnel_problem(&self, target: &Object) -> Option<String> {
        if !self.has("tunnelProblem") {
            return None;
        }
        let answer = self.ask("tunnelProblem", json!([target]))?;
        answer["r"].as_str().map(str::to_owned)
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        String::new()
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        self.base.open(target, ctx)
    }
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        self.base.record(opened, ctx)
    }
    fn down_message(&self, _: &Object, _: &str, _: &Opened) -> String {
        String::new()
    }
    fn back_message(&self) -> &'static str {
        ""
    }
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        self.base.decide(target, input, env)
    }
    fn agent_section(&self, _: &Object) -> String {
        String::new()
    }
}

/// The kinds of the recording, in its order, with the answers of the kinds of Node. One that `stand_ins` does not have
/// takes the rest from the postgres stand-in, under its own name.
pub fn kinds(attrs: &Value, recorded: &Arc<Recorded>) -> Kinds {
    let stand_ins = stand_ins::kinds();
    let wrapped = attrs.as_object().expect("the kinds").iter().map(|(key, attrs)| {
        let base = stand_ins.shared(key);
        let names = match &base {
            Some(base) => base.names(),
            None => {
                let postgres = stand_ins.by_key("postgres").expect("postgres").names();
                let key = ksp_base::own::intern(key);
                Box::leak(Box::new(Names {
                    key,
                    flag: Some(key),
                    label: key,
                    ..*postgres
                }))
            }
        };
        let kind: Arc<dyn Kind> = Arc::new(StandIn {
            names,
            own: false,
            base: base.unwrap_or_else(|| stand_ins.shared("postgres").expect("postgres")),
            attrs: attrs.clone(),
            recorded: recorded.clone(),
        });
        kind
    });
    Kinds(wrapped.collect())
}

/// The lines of a packed file of cases/, with the home folder of this process where the recording had its own.
pub fn lines(path: &str) -> impl Iterator<Item = Value> + use<> {
    let file = std::fs::File::open(path).unwrap_or_else(|error| panic!("{path}: {error}"));
    let home = ksp_base::paths::home_dir().expect("a home folder");
    let lines = BufReader::new(flate2::read::MultiGzDecoder::new(file)).lines();
    lines.map(move |line| {
        let line = line.expect("a line").replace("@@HOME@@", &home);
        // A line can hold what Node's kinds gave back for a text that is beyond the parser: it is given as null.
        js::parse(&line).unwrap_or_else(|_| {
            assert!(beyond_the_parser(&line), "a line that is no JSON: {line:.300}");
            Value::Null
        })
    })
}

fn route_list(inventory: &Inventory, ids: &[(String, String)]) -> Value {
    let routes = ids.iter().filter_map(|(kind, name)| {
        let route = inventory.route(kind, name)?;
        Some(json!([format!("{kind}:{name}"), route]))
    });
    routes.collect()
}

/// Everything that can be asked of a checked inventory, in the order and the words of `outcomeOf` of make.mjs.
pub fn outcome(inventory: &Inventory, kinds: &Kinds) -> Value {
    let kinds = &inventory.kinds(kinds);
    let targets: Vec<(String, &Value)> = kinds
        .0
        .iter()
        .flat_map(|kind| {
            let key = kind.names().key;
            let list = inventory.targets().get(key).and_then(Value::as_array);
            list.into_iter().flatten().map(move |target| (key.to_owned(), target))
        })
        .collect();
    let name = |target: &Value| target["name"].as_str().unwrap_or_default().to_owned();
    let forwards = inventory.forwards();
    let mut ids: Vec<(String, String)> = targets.iter().map(|(kind, t)| (kind.clone(), name(t))).collect();
    ids.extend(forwards.iter().map(|f| ("portforward".to_owned(), f.name.clone())));
    let reviewers = inventory.targets().get("reviewers").and_then(Value::as_object);
    let asked = ids.iter().cloned().chain(
        reviewers
            .into_iter()
            .flat_map(|r| r.keys().map(|name| ("reviewer".to_owned(), name.clone()))),
    );
    let old: Vec<Value> = asked
        .filter_map(|(kind, name)| {
            let texts = inventory.old_field_warnings(&kind, &name);
            (!texts.is_empty()).then(|| json!([format!("{kind}:{name}"), texts]))
        })
        .collect();
    let uses: Vec<Value> = targets
        .iter()
        .filter_map(|(kind, t)| {
            let forward = inventory.forward_of_target(kind, &name(t))?;
            Some(json!([format!("{kind}:{}", name(t)), forward]))
        })
        .collect();
    let refs: Vec<Value> = inventory
        .references()
        .iter()
        .map(|(reference, r)| {
            use ksp_base::credentials::Source;
            let source = match &r.source {
                Source::Secret(key) => json!({"from": "secret", "key": key}),
                Source::Env(key) => json!({"from": "env", "key": key}),
                Source::File(key) => json!({"from": "file", "key": key}),
                Source::Bash(args) => json!({"from": "bash", "args": args}),
                Source::Plain(value) => json!({"from": "plain", "value": value}),
            };
            json!([reference, {"source": source, "field": r.field, "fields": r.fields, "whole": r.whole}])
        })
        .collect();
    let forward_objects: Vec<Object> = forwards
        .iter()
        .map(ksp_inventory::portforward::Forward::to_object)
        .collect();
    let clusters: Vec<Option<&Object>> = inventory
        .new_clusters()
        .into_iter()
        .map(|name| inventory.forward_cluster(name))
        .collect();
    let all: Vec<&Value> = targets.iter().map(|(_, t)| *t).collect();
    json!({
        "inventory": inventory.targets(),
        "routes": route_list(inventory, &ids),
        "forwards": forward_objects,
        "uses": uses,
        "clusters": clusters,
        "clusterFiles": inventory.new_cluster_files(),
        "idle": inventory.forward_warnings(),
        "keyFiles": inventory.route_key_files(),
        "knownHosts": inventory.route_known_hosts(),
        "variables": inventory.credential_variables(kinds),
        "refs": refs,
        "files": inventory.credential_files(),
        "old": old,
        "shared": inventory.shared_old_field_warnings(&all, forwards),
    })
}

/// What Node takes and `js::parse` refuses (DIFFERENCES.md): a number that no f64 holds, 128 levels, half a surrogate.
pub fn beyond_the_parser(text: &str) -> bool {
    let (mut depth, mut deepest) = (0_i32, 0_i32);
    let (mut string, mut escaped) = (false, false);
    for c in text.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' if string => escaped = true,
            '"' => string = !string,
            '[' | '{' if !string => depth += 1,
            ']' | '}' if !string => depth -= 1,
            _ => {}
        }
        deepest = deepest.max(depth);
    }
    let huge = |word: &str| word.parse::<f64>().is_ok_and(f64::is_infinite);
    let number = |c: char| !(c.is_ascii_digit() || "+-.eE".contains(c));
    // \ud8.. to \udff.: either half of a pair.
    let half = || {
        text.match_indices("\\ud")
            .any(|(at, found)| text[at + found.len()..].starts_with(['8', '9', 'a', 'b', 'c', 'd', 'e', 'f']))
    };
    deepest >= 128 || text.split(number).any(huge) || half()
}
