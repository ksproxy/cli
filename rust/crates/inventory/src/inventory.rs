//! src/inventory.js: the inventory file, checked. Nothing of a route, a reference or a port forward is in the targets:
//! it is kept beside them, so that no copy or listing of the targets can carry it.

use crate::portforward::{
    Entry, FORWARD_KEY, FORWARD_KINDS, Forward, Forwards, SECTION_KEY, Section, SharedRoutes, check_forward_address,
    check_section, check_shared_route, held_by_targets, keep_forwards, settle_forwards, shared_names, take_forward,
    validate_forwarded,
};
use crate::raw_inventory::repeated_key_problem;
use ksp_base::checks::{
    Checked, DEFAULT_OUTPUT_KIB, InventoryError, MAX_OUTPUT_KIB, absolute_path, check_common, check_file_roots,
    check_integer, check_keys, check_secret_variable, check_service_url, check_tunnel, is_secret_name, is_target_name,
    known_hosts_files,
};
use ksp_base::credentials::{CredentialRefs, Reference};
use ksp_base::json_place::json_error_place;
use ksp_base::own::checked_kind;
use ksp_base::text::sanitize_for_terminal;
use ksp_base::traits::{Kind, Kinds, TunnelWay, ValidateCtx};
use ksp_base::trust::{MAX_FILE_BYTES, ReadError, read_limited_file};
use ksp_base::{Object, js, refs};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

// The old fields of a sample that name a variable, by the key of credentials that replaces each.
const SAMPLE_KEYS: [(&str, &str); 5] = [
    ("uriEnv", "uri"),
    ("userEnv", "user"),
    ("passwordEnv", "password"),
    ("apiKeyEnv", "apiKey"),
    ("tokenEnv", "token"),
];
const REVIEWER_KEYS: [&str; 5] = ["baseUrl", "model", "keyEnv", "timeoutSeconds", "maxCalls"];
// The keys that hold a setting of the whole file.
const SETTINGS: [&str; 4] = ["reviewers", "extraCaFiles", "secrets", "kinds"];

fn refused<T>(text: String) -> Checked<T> {
    Err(InventoryError(text))
}

/// An inventory that was checked.
#[derive(Default)]
pub struct Inventory {
    targets: Object,
    // "KIND:NAME" and the route of the tunnel or port forward.
    routes: Vec<(String, Object)>,
    refs: Vec<(String, Reference)>,
    files: Vec<String>,
    warnings: Vec<(String, Vec<String>)>,
    forwards: Forwards,
    // The kinds that the file defines (`keepKinds`).
    own: Vec<Arc<dyn Kind>>,
}

// The routes of a command can hold the paths of keys.
impl std::fmt::Debug for Inventory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inventory")
            .field("targets", &"***")
            .field("routes", &self.routes.len())
            .finish_non_exhaustive()
    }
}

// The identity file of a route, then the known hosts files of its options.
fn route_files(route: &Object) -> impl Iterator<Item = String> {
    let identity = route.get("identityFile").and_then(Value::as_str).map(str::to_owned);
    let known = known_hosts_files(route.get("options").unwrap_or(&Value::Null));
    identity.into_iter().chain(known)
}

// The kinds of ksproxy among `kinds`, without those of any inventory.
fn of_ksproxy(kinds: &Kinds) -> Kinds {
    let own = |kind: &&Arc<dyn Kind>| kind.base_key() == kind.names().key;
    Kinds(kinds.0.iter().filter(own).cloned().collect())
}

impl Inventory {
    /// `kindsOf`: the kinds of ksproxy, `kinds`, then those of this inventory.
    pub fn kinds(&self, kinds: &Kinds) -> Kinds {
        of_ksproxy(kinds).with_own(&self.own)
    }

    /// The targets of each kind, then `reviewers`, `extraCaFiles` and `secrets`.
    pub fn targets(&self) -> &Object {
        &self.targets
    }

    /// The route of one target, or of an entry under the kind "portforward"; None when it has no tunnel.
    pub fn route(&self, kind: &str, name: &str) -> Option<&Object> {
        let asked = format!("{kind}:{name}");
        self.routes
            .iter()
            .find(|(key, _)| *key == asked)
            .map(|(_, route)| route)
    }

    /// The entries of the port forwards, in the order of the section (`forwardsOf`).
    pub fn forwards(&self) -> &[Forward] {
        &self.forwards.list
    }

    /// The name of the entry that a target uses.
    pub fn forward_of_target(&self, kind: &str, name: &str) -> Option<&str> {
        let asked = format!("{kind}:{name}");
        let found = self.forwards.by_target.iter().find(|(target, _)| *target == asked);
        found.map(|(_, forward)| forward.as_str())
    }

    /// The new cluster of that name, or the kubernetes target of that name. Only the opener of a cluster gets it.
    pub fn forward_cluster(&self, name: &str) -> Option<&Object> {
        let named = |cluster: &&Object| cluster.get("name").and_then(Value::as_str) == Some(name);
        let new = self.forwards.clusters.iter().find(named);
        new.or_else(|| {
            let targets = self.targets.get("kubernetes").and_then(Value::as_array)?;
            targets.iter().filter_map(Value::as_object).find(named)
        })
    }

    /// The names of the new clusters, in the order of the section.
    pub fn new_clusters(&self) -> Vec<&str> {
        let names = self.forwards.clusters.iter();
        names.filter_map(|cluster| cluster.get("name")?.as_str()).collect()
    }

    /// The files of the new clusters, which no local target may reach.
    pub fn new_cluster_files(&self) -> Vec<String> {
        self.forwards.cluster_files()
    }

    /// The warnings of `ksproxy check` about the section.
    pub fn forward_warnings(&self) -> Vec<String> {
        self.forwards.warnings()
    }

    /// The files of the service tunnels and of the port forwards, which no local target may reach (`routeKeyFiles`).
    pub fn route_key_files(&self) -> Vec<String> {
        let routes = self.routes.iter().flat_map(|(_, route)| route_files(route));
        routes.chain(self.forwards.cluster_files()).collect()
    }

    /// The known hosts files that the options of the routes name.
    pub fn route_known_hosts(&self) -> Vec<String> {
        let options = self.routes.iter().filter_map(|(_, route)| route.get("options"));
        options.flat_map(known_hosts_files).collect()
    }

    /// Every variable that holds a credential, for the environment of the programs that ksproxy runs. `kinds` may be
    /// those of ksproxy or those of this inventory: its own kinds are read either way.
    pub fn credential_variables(&self, kinds: &Kinds) -> Vec<String> {
        let kinds = self.kinds(kinds);
        let clusters = cluster_ways(&self.forwards.clusters);
        let ways = self.routes.iter().map(|(_, route)| route).chain(&clusters);
        let named = named_secrets(&kinds, &self.targets, ways);
        let names = named.iter().filter_map(|name| refs::secret_name_of(name));
        names.map(str::to_owned).collect()
    }

    /// Each reference of the file and what it stands for.
    pub fn references(&self) -> &[(String, Reference)] {
        &self.refs
    }

    /// The paths of the file sources, which no local target may reach.
    pub fn credential_files(&self) -> &[String] {
        &self.files
    }

    /// The warnings for the old fields of one entry: `kind` a kind key, "portforward" or "reviewer".
    pub fn old_field_warnings(&self, kind: &str, name: &str) -> &[String] {
        let asked = format!("{kind}:{name}");
        let found = self.warnings.iter().find(|(id, _)| *id == asked);
        found.map_or(&[], |(_, texts)| texts)
    }

    /// The warnings for old fields that stand on no target: those of the reviewers that the targets given use, then
    /// those of the port forwards given.
    pub fn shared_old_field_warnings(&self, targets: &[&Value], forwards: &[Forward]) -> Vec<String> {
        let mut reviewers = Vec::new();
        for target in targets {
            let review = target.get("review").filter(|review| js::is_truthy(review));
            if let Some(review) = review {
                let reviewer = js::to_text(review.get("reviewer").unwrap_or(&Value::Null));
                if !reviewers.contains(&reviewer) {
                    reviewers.push(reviewer);
                }
            }
        }
        let of = |kind: &str, name: &str| {
            let texts = self.old_field_warnings(kind, name).iter();
            texts
                .map(|text| format!("{kind} \"{name}\": {text}"))
                .collect::<Vec<_>>()
        };
        let reviewers = reviewers.iter().flat_map(|name| of("reviewer", name));
        let forwards = forwards.iter().flat_map(|forward| of(FORWARD_KEY, &forward.name));
        reviewers.chain(forwards).collect()
    }
}

// The sample entry of a kind in the form of credentials: each value from a source object.
fn in_new_form(entry: &Object) -> Object {
    let secret = |key: &Value| json!({"from": "secret", "key": key});
    let mut out = Object::new();
    let mut credentials = Object::new();
    // The object stands where the first field that it replaces stood.
    let put = |out: &mut Object, credentials: &mut Object, key: &str, value: Value| {
        credentials.insert(key.into(), value);
        out.insert("credentials".into(), credentials.clone().into());
    };
    for (field, value) in entry {
        match (SAMPLE_KEYS.iter().find(|(old, _)| old == field), field.as_str()) {
            (Some((_, key)), _) => put(&mut out, &mut credentials, key, secret(value)),
            (None, "user") => put(&mut out, &mut credentials, "user", value.clone()),
            (None, "kubeconfig" | "clientConfig") => {
                put(&mut out, &mut credentials, field, json!({"from": "file", "key": value}));
            }
            (None, "auth") => {
                let bearer = value.get("bearerEnv").unwrap_or(&Value::Null);
                put(&mut out, &mut credentials, "token", secret(bearer));
            }
            (None, "env") => {
                let one = |one: &Value| one.get("fromEnv").map_or_else(|| one.clone(), secret);
                let env = value.as_object().into_iter().flatten();
                let env: Object = env.map(|(name, value)| (name.clone(), one(value))).collect();
                out.insert("env".into(), env.into());
            }
            (None, _) => {
                out.insert(field.clone(), value.clone());
            }
        }
    }
    out
}

/// What `ksproxy init` writes: under "targets", the sample of each kind in list order, with ports that are not in
/// `taken` for a kind that has them (`sampleInventory`).
pub fn sample_inventory(kinds: &Kinds, taken: &BTreeSet<u16>) -> Object {
    let mut targets = Object::new();
    for kind in &kinds.0 {
        let sample = kind.sample();
        if sample.is_empty() {
            continue;
        }
        let sample = kind.free_sample(taken).unwrap_or(sample);
        let entries: Vec<Value> = sample.iter().map(|entry| in_new_form(entry).into()).collect();
        targets.insert(kind.names().key.into(), entries.into());
    }
    Object::from_iter([("targets".to_owned(), targets.into())])
}

fn check_reviewers(raw: Option<&Value>, credentials: &mut CredentialRefs) -> Checked<Object> {
    let mut out = Object::new();
    let Some(raw) = raw else {
        return Ok(out);
    };
    let Some(raw) = raw.as_object() else {
        return refused("inventory: reviewers: must be an object".into());
    };
    for (name, entry) in raw {
        let place = format!("reviewer \"{name}\"");
        if !is_target_name(name) {
            return refused(format!("{place}: name: must match /^[a-z0-9][a-z0-9-]{{0,30}}$/"));
        }
        let Some(entry) = entry.as_object() else {
            return refused(format!("{place}: must be an object"));
        };
        let taken = credentials.take("reviewer", entry, &place, &format!("the reviewer {name}"))?;
        credentials.keep(&format!("reviewer:{name}"), taken.warnings.clone());
        check_keys(&taken.entry, &REVIEWER_KEYS, &place)?;
        let base = entry.get("baseUrl").unwrap_or(&Value::Null);
        let base = check_service_url(base, &format!("{place}: baseUrl"))?;
        let printable = |model: &&str| (1..=200).contains(&model.len()) && model.bytes().all(|b| b.is_ascii_graphic());
        let Some(model) = entry.get("model").and_then(Value::as_str).filter(printable) else {
            return refused(format!(
                "{place}: model: must be 1 to 200 printable characters without spaces"
            ));
        };
        let key_env = taken.entry.get("keyEnv");
        if let Some(key_env) = key_env {
            check_secret_variable(key_env, &format!("{place}: keyEnv"), "the key")?;
        }
        let timeout = check_integer(
            entry.get("timeoutSeconds"),
            10.into(),
            1,
            60,
            &format!("{place}: timeoutSeconds"),
        )?;
        let calls = check_integer(
            entry.get("maxCalls"),
            200.into(),
            1,
            100_000,
            &format!("{place}: maxCalls"),
        )?;
        let base = if base.ends_with('/') { base } else { format!("{base}/") };
        let mut made = Object::new();
        made.insert("name".into(), name.as_str().into());
        made.insert("baseUrl".into(), base.into());
        made.insert("model".into(), model.into());
        made.insert("keyEnv".into(), key_env.cloned().unwrap_or(Value::Null));
        made.insert("timeoutSeconds".into(), timeout);
        made.insert("maxCalls".into(), calls);
        taken.restore(&mut made, false);
        out.insert(name.clone(), made.into());
    }
    Ok(out)
}

// The extra CA files that every TLS connection of ksproxy trusts on top of the usual CAs: each { written, path }.
fn check_extra_ca_files(raw: Option<&Value>) -> Checked<Vec<Value>> {
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    let Some(raw) = raw.as_array() else {
        return refused("inventory: extraCaFiles: must be a list of paths".into());
    };
    if raw.is_empty() {
        return refused("inventory: extraCaFiles: must name at least one file".into());
    }
    let mut seen = BTreeMap::new();
    let mut out = Vec::new();
    for (i, written) in raw.iter().enumerate() {
        let place = format!("inventory: extraCaFiles[{i}]");
        let file = js::path::resolve_in("/", &[&absolute_path(written, &place)?]);
        if let Some(first) = seen.get(&file) {
            return refused(format!("{place}: names the same file as extraCaFiles[{first}]"));
        }
        seen.insert(file.clone(), i);
        out.push(json!({"written": written, "path": file}));
    }
    Ok(out)
}

// What the new clusters of the port forwards open with: the tunnel of each that has one, and its kubeconfig.
fn cluster_ways(clusters: &[Object]) -> Vec<Object> {
    let mut ways = Vec::new();
    for cluster in clusters {
        ways.extend(cluster.get("tunnel").and_then(Value::as_object).cloned());
        let kubeconfig = cluster.get("kubeconfig").cloned().unwrap_or(Value::Null);
        ways.push(Object::from_iter([("kubeconfig".to_owned(), kubeconfig)]));
    }
    ways
}

// What holds a credential, each a variable's name or a reference: the key of each reviewer that names one, what each
// kind with secrets names for its entries, then the saved password and the key file or kubeconfig from a source of each
// connection that no target opens itself (`ways`).
fn named_secrets<'a>(kinds: &Kinds, inventory: &Object, ways: impl Iterator<Item = &'a Object>) -> Vec<String> {
    let reviewers = inventory.get("reviewers").and_then(Value::as_object);
    let keys = reviewers.into_iter().flat_map(|reviewers| reviewers.values());
    let mut names: Vec<String> = keys
        .filter_map(|reviewer| reviewer.get("keyEnv")?.as_str().map(str::to_owned))
        .collect();
    for kind in &kinds.0 {
        let targets = inventory.get(kind.names().key).and_then(Value::as_array);
        for target in targets.into_iter().flatten().filter_map(Value::as_object) {
            names.extend(kind.secrets(target).env);
        }
    }
    for way in ways {
        names.extend(way.get("passwordEnv").and_then(Value::as_str).map(str::to_owned));
        let files = [way.get("identityFile"), way.get("kubeconfig")].into_iter().flatten();
        let sources = files.filter(|value| refs::is_secret_ref(value));
        names.extend(sources.filter_map(Value::as_str).map(str::to_owned));
    }
    names
}

// The key secrets: for a variable name, the command that gives its value. A name must be one that a target or a
// reviewer uses; the text of a mistake never repeats a key that is no name, which may be a mistyped secret.
fn check_secrets(raw: Option<&Value>, used: &[String]) -> Checked<Object> {
    let mut out = Object::new();
    let Some(raw) = raw else {
        return Ok(out);
    };
    let Some(raw) = raw.as_object() else {
        return refused("inventory: secrets: must be an object".into());
    };
    for (name, entry) in raw {
        if !is_secret_name(name) {
            return refused(
                "inventory: secrets: a key must be the name of an environment variable (capitals, digits and \"_\") that does not start with KSPROXY_".into(),
            );
        }
        let place = format!("inventory: secrets: {name}");
        check_secret_variable(&name.as_str().into(), &place, "the secret")?;
        let Some(entry) = entry.as_object() else {
            return refused(format!("{place}: must be an object"));
        };
        check_keys(entry, &["command"], &place)?;
        let word = |word: &Value| word.as_str().is_some_and(|w| !w.is_empty() && !w.contains('\0'));
        let command = entry.get("command").and_then(Value::as_array);
        let command = command.filter(|c| (1..=32).contains(&c.len()) && c.iter().all(word));
        let Some(command) = command else {
            return refused(format!("{place}: command: must be a list of 1 to 32 non-empty strings"));
        };
        let program = command.first().and_then(Value::as_str).unwrap_or_default();
        if program.contains('/') && !js::path::is_absolute(program) {
            return refused(format!(
                "{place}: command: the program must be a name found on PATH or an absolute path"
            ));
        }
        if !used.contains(name) {
            return refused(format!("{place}: no target or reviewer uses it"));
        }
        out.insert(name.clone(), json!({"command": command}));
    }
    Ok(out)
}

// The tunnel of one entry. Only a brokered kind is concerned: it gets the entry without tunnel.
fn take_tunnel(kind: &dyn Kind, mut entry: Object, place: &str) -> Checked<(Object, Option<Object>)> {
    if !kind.brokered() {
        return Ok((entry, None));
    }
    let Some(tunnel) = entry.shift_remove("tunnel") else {
        return Ok((entry, None));
    };
    if kind.tunnel_way() == TunnelWay::None {
        return refused(format!("{place}: this kind cannot use a tunnel"));
    }
    let route = check_tunnel(&tunnel, place)?;
    Ok((entry, Some(route)))
}

// The route as it is kept: host and jumps, the settings of the connection that are given, and for a target that uses a
// port forward the name of the entry, its "to", and through a cluster its place.
fn frozen_route(route: &Object, forward: Option<&Entry>) -> Object {
    let mut out = Object::new();
    for key in ["host", "jumps", "identityFile", "options", "passwordEnv"] {
        if let Some(value) = route.get(key) {
            out.insert(key.into(), value.clone());
        }
    }
    if let Some(forward) = forward {
        out.insert("forward".into(), forward.name.as_str().into());
        out.insert("expect".into(), forward.to.as_str().into());
        out.extend(forward.cluster.clone().unwrap_or_default());
    }
    out
}

// What is wrong with the kinds in `left`, which stand at the top level beside "targets".
fn left_text(left: &[&str], targets: &Object) -> String {
    let (inside, outside): (Vec<&str>, Vec<&str>) = left.iter().partition(|key| targets.contains_key(**key));
    let say = |keys: Vec<&str>, one: &str, more: &str| {
        let named: Vec<String> = keys.iter().map(|key| format!("\"{key}\"")).collect();
        let rest = if keys.len() == 1 { one } else { more };
        (!keys.is_empty()).then(|| format!("{} {rest}", named.join(", ")))
    };
    let inside = say(
        inside,
        "is at the top level and in \"targets\": put its entries into the list in \"targets\"",
        "are at the top level and in \"targets\": put their entries into the lists in \"targets\"",
    );
    let outside = say(
        outside,
        "is at the top level, but this file has \"targets\": move it into \"targets\"",
        "are at the top level, but this file has \"targets\": move them into \"targets\"",
    );
    [inside, outside].into_iter().flatten().collect::<Vec<_>>().join("; ")
}

// The kinds that the file defines, the key `kinds`: none when left out. Each is checked, also one without a target.
fn check_kinds(raw: Option<&Value>, kinds: &Kinds) -> Checked<Vec<Arc<dyn Kind>>> {
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    let Some(raw) = raw.as_object() else {
        return refused("inventory: kinds: must be an object".into());
    };
    let checked = raw
        .iter()
        .map(|(name, definition)| checked_kind(kinds, name, definition));
    checked.collect()
}

// The object of a file that holds the list of each kind: the file itself, or its "targets".
fn kind_lists<'a>(raw: &'a Object, kinds: &[&'static str]) -> Checked<&'a Object> {
    let known = [&["targets"][..], kinds, &SETTINGS, &[SECTION_KEY]].concat();
    check_keys(raw, &known, "inventory")?;
    let (mut targets, mut place) = (raw, "inventory");
    if let Some(value) = raw.get("targets") {
        place = "inventory: targets";
        let Some(inner) = value.as_object() else {
            return refused(format!("{place}: must be an object"));
        };
        let left: Vec<&str> = raw
            .keys()
            .map(String::as_str)
            .filter(|key| kinds.contains(key))
            .collect();
        if !left.is_empty() {
            return refused(format!("inventory: {}", left_text(&left, inner)));
        }
        if inner.contains_key(SECTION_KEY) {
            return refused(format!(
                "inventory: \"{SECTION_KEY}\" is in \"targets\", but the port forwards are a section of their own, beside \"targets\": move it to the top level"
            ));
        }
        if let Some(setting) = inner.keys().find(|key| SETTINGS.contains(&key.as_str())) {
            return refused(format!(
                "inventory: \"{setting}\" is in \"targets\", but it is a setting of the whole file: move it to the top level"
            ));
        }
        check_keys(inner, kinds, place)?;
        targets = inner;
    }
    for key in kinds {
        if targets.get(*key).is_some_and(|list| !list.is_array()) {
            return refused(format!("{place}: {key}: must be an array"));
        }
    }
    Ok(targets)
}

// What the check of the targets reads and adds to.
struct Checking<'a> {
    credentials: CredentialRefs,
    reviewers: Object,
    seen_ports: BTreeSet<u16>,
    // A name is used once, whatever the kind, the entries of the port forwards included.
    seen_names: BTreeMap<String, String>,
    routes: Vec<(String, Object)>,
    shared: SharedRoutes,
    // "KIND:NAME" of each target that uses a port forward, with the name of the entry.
    uses: Vec<(String, String)>,
    section: Section<'a>,
}

impl Checking<'_> {
    fn target(&mut self, kind: &dyn Kind, entry: &Value, i: usize) -> Checked<Value> {
        let key = kind.names().key;
        let place = check_common(key, entry, i, &mut self.seen_names)?;
        let mut rest = entry.as_object().cloned().unwrap_or_default();
        // maxOutputKiB, fileRoots and the tunnel are checked here, the same for every kind, and the kind checks the
        // rest of the entry.
        let written_limit = rest.shift_remove("maxOutputKiB");
        let written_roots = rest.shift_remove("fileRoots");
        let limit = check_integer(
            written_limit.as_ref(),
            Value::Null,
            DEFAULT_OUTPUT_KIB.cast_signed(),
            MAX_OUTPUT_KIB.cast_signed(),
            &format!("{place}: maxOutputKiB"),
        )?;
        let roots = check_file_roots(written_roots.as_ref(), &place)?;
        let name = rest.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
        let taken = self.credentials.take(kind.base_key(), &rest, &place, &name)?;
        self.credentials.keep(&format!("{key}:{name}"), taken.warnings.clone());
        let id = format!("{key}:{name}");
        let checked = (|| {
            let (unforwarded, forward) = take_forward(kind, taken.entry.clone(), &place, &self.section)?;
            let (own, mut written) = take_tunnel(kind, unforwarded, &place)?;
            if let Some(route) = written.as_mut() {
                taken.restore(route, true);
            }
            let route = forward.map(|forward| forward.route.clone()).or(written);
            let mut ctx = ValidateCtx {
                reviewers: &self.reviewers,
                seen_ports: &mut self.seen_ports,
            };
            let mut target = validate_forwarded(kind, &own, &place, &mut ctx, forward)?;
            taken.restore(&mut target, false);
            if written_limit.is_some() {
                target.insert("maxOutputKiB".into(), limit.clone());
            }
            if let Some(roots) = roots.clone() {
                target.insert("fileRoots".into(), roots.into());
            }
            if let Some(forward) = forward {
                check_forward_address(kind, &target, &place, forward)?;
                self.uses.push((id.clone(), forward.name.clone()));
            }
            if let Some(route) = route {
                // The problem of a tunnel is known without a secret, and its text refuses the route of this target.
                if let Some(problem) = kind.tunnel_problem(&target) {
                    return refused(format!("{place}: tunnel: {problem}"));
                }
                if forward.is_none() {
                    let host = js::to_text(route.get("host").unwrap_or(&Value::Null));
                    let said = |old| {
                        let [identity_file, options, password] = shared_names(old, "tunnel.");
                        format!(
                            "{place}: tunnel: every target behind {host} must give the same {identity_file}, {options} and {password}, or none (they share one connection)"
                        )
                    };
                    check_shared_route(&route, &mut self.shared, said, rest.get("tunnel"))?;
                }
                self.routes.push((id.clone(), frozen_route(&route, forward)));
            }
            Ok(target.into())
        })();
        checked.map_err(|error| taken.rename(error))
    }
}

/// The checked inventory of the JSON of a file (`validateInventory`).
pub fn validate_inventory(raw: &Value, kinds: &Kinds) -> Checked<Inventory> {
    let Some(raw) = raw.as_object() else {
        return refused("inventory: top level must be an object".into());
    };
    let kinds = of_ksproxy(kinds);
    let own = check_kinds(raw.get("kinds"), &kinds)?;
    let kinds = kinds.with_own(&own);
    let keys: Vec<&'static str> = kinds.0.iter().map(|kind| kind.names().key).collect();
    let lists = kind_lists(raw, &keys)?;
    let commands = raw.get("secrets").and_then(Value::as_object);
    let commands = commands.map_or_else(Vec::new, |secrets| secrets.keys().cloned().collect());
    let mut credentials = CredentialRefs::new(commands);
    let reviewers = check_reviewers(raw.get("reviewers"), &mut credentials)?;
    let mut seen_ports = BTreeSet::new();
    let extra_ca_files = check_extra_ca_files(raw.get("extraCaFiles"))?;
    let mut seen_names = BTreeMap::new();
    // The port forwards come first, so that a target can name one; their routes once the ssh and kubernetes targets are
    // checked, as an entry may go through one of them.
    let held = held_by_targets(lists, &keys);
    let section = check_section(
        raw.get(SECTION_KEY),
        &mut seen_names,
        &mut seen_ports,
        &held,
        &mut credentials,
    )?;
    let mut checking = Checking {
        credentials,
        reviewers,
        seen_ports,
        seen_names,
        routes: Vec::new(),
        shared: SharedRoutes::default(),
        uses: Vec::new(),
        section,
    };
    let mut targets = Object::new();
    let mut settled = false;
    for kind in &kinds.0 {
        let key = kind.names().key;
        if !settled && !FORWARD_KINDS.contains(&key) {
            settled = true;
            let ssh = targets.get("ssh").and_then(Value::as_array);
            let ssh = ssh.map_or(&[][..], Vec::as_slice);
            settle_forwards(&mut checking.section, ssh, &mut checking.shared)?;
            let routes = checking.section.entries.iter().map(|entry| {
                let id = format!("{FORWARD_KEY}:{}", entry.name);
                (id, frozen_route(&entry.route, Some(entry)))
            });
            checking.routes.extend(routes);
        }
        let list = lists.get(key).and_then(Value::as_array);
        let list = list.into_iter().flatten().enumerate();
        let checked = list.map(|(i, entry)| checking.target(kind.as_ref(), entry, i));
        let checked = checked.collect::<Checked<Vec<Value>>>()?;
        targets.insert(key.into(), checked.into());
    }
    let forwards = keep_forwards(&checking.section, checking.uses);
    targets.insert("reviewers".into(), checking.reviewers.into());
    // A command of secrets is for an old field, which names a variable: a source of credentials never runs one. What
    // names a source, such as "secret NAME", holds a space, which no key of secrets does.
    let clusters = cluster_ways(&forwards.clusters);
    let ways = checking.routes.iter().map(|(_, route)| route).chain(&clusters);
    let used = named_secrets(&kinds, &targets, ways);
    let secrets = check_secrets(raw.get("secrets"), &used)?;
    targets.insert("extraCaFiles".into(), extra_ca_files.into());
    targets.insert("secrets".into(), secrets.into());
    Ok(Inventory {
        targets,
        routes: checking.routes,
        refs: checking.credentials.refs,
        files: checking.credentials.files,
        warnings: checking.credentials.warnings,
        forwards,
        own,
    })
}

// Whether the text holds a "\*" that no other backslash stands before.
fn lone_star_escape(text: &str) -> bool {
    text.match_indices("\\*")
        .any(|(at, _)| !text.get(..at).is_some_and(|before| before.ends_with('\\')))
}

/// The checked inventory of a file; `init_hint` is the command that makes one (`loadInventory`).
pub fn load_inventory(file: &str, init_hint: &str, kinds: &Kinds) -> Checked<Inventory> {
    let bytes = read_limited_file(file, false, MAX_FILE_BYTES).map_err(|error| {
        InventoryError(match &error {
            ReadError::System(system, _) if system.kind() == std::io::ErrorKind::NotFound => {
                format!("inventory not found: {file}; run: {init_hint}")
            }
            _ => format!("cannot read inventory {file}: {}", error.message(file)),
        })
    })?;
    let text = String::from_utf8_lossy(&bytes);
    let Ok(raw) = js::parse(&text) else {
        // Only the place is said: the text next to the mistake can be a secret.
        let place = json_error_place(&text).map_or_else(String::new, |place| {
            format!(" at line {}, column {}", place.line, place.column)
        });
        let hint = if lone_star_escape(&text) {
            "; in the inventory file a backslash is written twice: \\\\*"
        } else {
            ""
        };
        return refused(format!("inventory {file} is not valid JSON{place}{hint}"));
    };
    if let Some(problem) = repeated_key_problem(&text) {
        return refused(format!("inventory {file}: {problem}"));
    }
    // The text can hold a key of the file, and every command prints it.
    validate_inventory(&raw, kinds).map_err(|error| InventoryError(sanitize_for_terminal(&error.0)))
}

#[cfg(test)]
mod tests;
