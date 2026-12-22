//! src/portforward.js: the section "portforwards" of an inventory file, the field portforward of a target, and the text
//! about a route as it may be shown. An entry is a way to one service; the entries, their routes and their new clusters
//! are kept beside the targets, never in them: no listing of the inventory carries one, and no agent gets one.

#![allow(dead_code)] // until inventory.rs calls it

use ksp_base::checks::{
    CLUSTER_HOST, Checked, InventoryError, KUBE_CONNECTION_KEYS, SSH_CONNECTION_KEYS, absolute_path, check_common,
    check_keys, check_kubeconfig_path, check_port, check_to, known_hosts_files, kube_connection, ssh_connection,
};
use ksp_base::credentials::{CredentialRefs, Taken};
use ksp_base::traits::{Kind, TunnelWay, ValidateCtx};
use ksp_base::{Env, Object, js, refs};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The key of the section.
pub const SECTION_KEY: &str = "portforwards";
/// The field of a target that names an entry, and the prefix of the key of the route of an entry.
pub const FORWARD_KEY: &str = "portforward";
/// The kinds of the section, in the order in which the entries are checked.
pub const FORWARD_KINDS: [&str; 2] = ["ssh", "kubernetes"];
/// The fields of an entry of either kind.
const OWN_KEYS: [&str; 5] = ["name", "to", "localPort", "description", "target"];
/// The fields of a target that are for the agent: refused in an entry with a text of their own.
const AGENT_KEYS: [&str; 8] = [
    "allow",
    "block",
    "review",
    "init",
    "manifestRoots",
    "proxyPort",
    "fileRoots",
    "maxOutputKiB",
];
/// The kinds that take their host and port from "to", unless a connection string names the server.
const ADDRESS_KINDS: [&str; 3] = ["postgres", "mysql", "redis"];
/// The refusal of a "to" through a cluster.
pub const BAD_CLUSTER_TO: &str =
    "through a cluster it must be SERVICE.NAMESPACE.svc:PORT or POD.SERVICE.NAMESPACE.svc:PORT";

fn refused<T>(text: String) -> Checked<T> {
    Err(InventoryError(text))
}

/// The fields of a new server or cluster.
fn connection_keys(kind: &str) -> &'static [&'static str] {
    if kind == "ssh" {
        &SSH_CONNECTION_KEYS
    } else {
        &KUBE_CONNECTION_KEYS
    }
}

// The kind of a list with its article, in a text.
fn a_kind(kind: &str) -> &'static str {
    if kind == "ssh" { "an ssh" } else { "a kubernetes" }
}

fn ways(kind: &str) -> &'static str {
    if kind == "ssh" {
        "either \"target\", the name of an ssh target of this file, or a new server: \"host\", with optional \"credentials\", \"options\" and \"jumps\""
    } else {
        "either \"target\", the name of a kubernetes target of this file, or a new cluster: \"credentials\" with a \"kubeconfig\", and an optional \"tunnel\""
    }
}

/// The service or pod that "to" names through a cluster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClusterPlace {
    pub namespace: String,
    pub service: String,
    pub pod: Option<String>,
    pub port: u16,
}

impl ClusterPlace {
    /// The object of the JavaScript, with its keys in the same order.
    pub fn to_object(&self) -> Object {
        let mut out = Object::new();
        out.insert("namespace".into(), self.namespace.as_str().into());
        out.insert("service".into(), self.service.as_str().into());
        if let Some(pod) = &self.pod {
            out.insert("pod".into(), pod.as_str().into());
        }
        out.insert("port".into(), self.port.into());
        out
    }
}

// An RFC 1123 label: small letters, digits and "-", not at either end, at most 63.
fn is_cluster_label(part: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    part.len() <= 63
        && part.bytes().next().is_some_and(plain)
        && part.bytes().last().is_some_and(plain)
        && part.bytes().all(|b| plain(b) || b == b'-')
}

/// SERVICE.NAMESPACE.svc:PORT or POD.SERVICE.NAMESPACE.svc:PORT, each also with .cluster.local after svc (`clusterTo`).
/// The message never repeats the value.
pub fn cluster_to(to: &Value) -> Result<ClusterPlace, &'static str> {
    let (name, port) = to.as_str().and_then(|to| to.rsplit_once(':')).ok_or(BAD_CLUSTER_TO)?;
    let digits = port.len() <= 5 && !port.starts_with('0') && port.bytes().all(|b| b.is_ascii_digit());
    let port = port.parse::<u16>().ok().filter(|_| digits && !name.is_empty());
    let mut parts: Vec<&str> = name.split('.').collect();
    if parts.len() > 2 && parts.ends_with(&["cluster", "local"]) {
        parts.truncate(parts.len() - 2);
    }
    let svc = parts.pop() == Some("svc");
    let labels = svc && (2..=3).contains(&parts.len()) && parts.iter().all(|part| is_cluster_label(part));
    let mut parts = parts.into_iter().rev().map(str::to_owned);
    match (port, labels, parts.next(), parts.next()) {
        (Some(port), true, Some(namespace), Some(service)) => Ok(ClusterPlace {
            namespace,
            service,
            pod: parts.next(),
            port,
        }),
        _ => Err(BAD_CLUSTER_TO),
    }
}

/// What the targets of a file hold, before they are checked, since the entries come first.
pub(crate) struct Held<'a> {
    /// The name of each target and the key of its kind.
    names: BTreeMap<&'a str, &'static str>,
    /// The ports of the kubernetes targets.
    ports: BTreeSet<u16>,
    /// The kubeconfig of each kubernetes target with a name and a path, and that name.
    kubeconfigs: BTreeMap<String, &'a str>,
    /// The ssh targets as the file holds them, by name.
    written: BTreeMap<&'a str, &'a Value>,
}

// The entries of a list that are objects.
fn objects<'a>(lists: &'a Object, key: &str) -> impl Iterator<Item = &'a Object> {
    let list = lists.get(key).and_then(Value::as_array);
    list.into_iter().flatten().filter_map(Value::as_object)
}

fn port_of(value: &Value) -> Option<u16> {
    value.as_u64().and_then(|port| u16::try_from(port).ok())
}

/// `lists` is the object that holds the list of each kind, and `keys` are the keys of the kinds (`heldByTargets`).
pub(crate) fn held_by_targets<'a>(lists: &'a Object, keys: &[&'static str]) -> Held<'a> {
    let name = |entry: &'a Object| entry.get("name").and_then(Value::as_str);
    let mut held = Held {
        names: BTreeMap::new(),
        ports: BTreeSet::new(),
        kubeconfigs: BTreeMap::new(),
        written: BTreeMap::new(),
    };
    for key in keys {
        held.names
            .extend(objects(lists, key).filter_map(|entry| Some((name(entry)?, *key))));
    }
    for entry in objects(lists, "kubernetes") {
        let tunnel = entry.get("tunnel").and_then(|tunnel| tunnel.get("localPort"));
        held.ports.extend(
            [entry.get("proxyPort"), tunnel]
                .into_iter()
                .flatten()
                .filter_map(port_of),
        );
        if let (Some(name), Some(cluster)) = (name(entry), cluster_key(entry)) {
            held.kubeconfigs.insert(cluster, name);
        }
    }
    for entry in lists.get("ssh").and_then(Value::as_array).into_iter().flatten() {
        if let Some(name) = entry.get("name").and_then(Value::as_str) {
            held.written.insert(name, entry);
        }
    }
    held
}

// What tells which cluster an entry is, as it is written: the resolved file of its kubeconfig, or the source of
// credentials that gives its content, the same for the same source. None when it holds neither.
fn cluster_key(entry: &Object) -> Option<String> {
    let source = entry.get("credentials").and_then(|c| c.get("kubeconfig"));
    let kubeconfig = entry.get("kubeconfig");
    let from = source.and_then(|source| source.get("from"));
    match source.filter(|source| source.is_object()) {
        Some(source) if kubeconfig.is_none() && from.and_then(Value::as_str) != Some("file") => {
            let what = source
                .get("key")
                .filter(|key| !key.is_null())
                .or_else(|| source.get("args"));
            Some(js::stringify(&json!([from, what])))
        }
        _ => file_of(kubeconfig.filter(|k| !k.is_null()).or_else(|| source?.get("key"))?),
    }
}

// The file of a path as `absolute_path` takes it, resolved, or None when it is no such path.
fn file_of(value: &Value) -> Option<String> {
    let file = absolute_path(value, "kubeconfig").ok()?;
    Some(js::path::resolve_in("/", &[&file]))
}

// Runs a check of a port with the ports that an entry sees: those of the entries and targets checked before it, and
// those of the targets, which come later. `but` is the tunnel port of the first entry of the same cluster, which a
// second entry gives again: no port of its own.
fn with_ports<T>(
    seen: &mut BTreeSet<u16>,
    held: &BTreeSet<u16>,
    but: Option<u16>,
    check: impl FnOnce(&mut BTreeSet<u16>) -> T,
) -> T {
    let mut taken: BTreeSet<u16> = seen.union(held).copied().collect();
    if let Some(but) = but {
        taken.remove(&but);
    }
    let before = taken.clone();
    let checked = check(&mut taken);
    seen.extend(taken.difference(&before));
    checked
}

// The "to" of an entry through ssh: host:port, or [IPv6]:port without jumps.
fn check_ssh_to(to: &Value, place: &str, jumped: bool) -> Checked<()> {
    check_to(to, jumped).map_err(|error| InventoryError(format!("{place}: to: {error}")))
}

/// One entry of the section.
pub(crate) struct Entry {
    pub(crate) name: String,
    // As the file holds it.
    written: Value,
    description: String,
    pub(crate) kind: &'static str,
    pub(crate) to: String,
    local_port: Option<u16>,
    // The name of the existing target.
    target: Option<String>,
    // The kubeconfig that says which new cluster it is.
    cluster_file: Option<String>,
    // What `ssh_connection` or `kube_connection` gave for a new server or cluster.
    connection: Option<Object>,
    place: Option<ClusterPlace>,
    // What its messages start with.
    at: String,
    /// The route, once the entries are settled.
    pub(crate) route: Object,
    /// Through a cluster: its name under "kubernetes", then the place of the service.
    pub(crate) cluster: Option<Object>,
}

/// A cluster that only the section names, called after its first entry.
pub(crate) struct NewCluster {
    file: String,
    pub(crate) name: String,
    pub(crate) kubeconfig: Value,
    pub(crate) tunnel: Value,
}

/// The section of a file.
#[derive(Default)]
pub(crate) struct Section<'a> {
    pub(crate) entries: Vec<Entry>,
    pub(crate) clusters: Vec<NewCluster>,
    written: BTreeMap<&'a str, &'a Value>,
}

impl Section<'_> {
    pub(crate) fn entry(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.name == name)
    }
}

// What the check of one entry reads and adds to.
struct Checking<'a, 'b> {
    seen_ports: &'b mut BTreeSet<u16>,
    held: &'b Held<'a>,
    clusters: &'b mut Vec<NewCluster>,
    credentials: &'b mut CredentialRefs,
}

impl Checking<'_, '_> {
    // A new server or cluster takes credentials as a target of its kind does.
    fn take(&mut self, kind: &str, entry: &Object, place: &str, name: &str) -> Checked<Taken> {
        let own = self
            .credentials
            .take(kind, entry, place, &format!("{FORWARD_KEY} {name}"))?;
        self.credentials
            .keep(&format!("{FORWARD_KEY}:{name}"), own.warnings.clone());
        Ok(own)
    }

    fn entry(&mut self, kind: &'static str, raw: &Value, object: &Object, name: &str, place: &str) -> Checked<Entry> {
        if let Some(agent) = AGENT_KEYS.iter().find(|key| object.contains_key(**key)) {
            let text = if *agent == "proxyPort" {
                "a port forward needs none, since no agent uses it"
            } else {
                "a port forward has no rules, since the agent cannot use it"
            };
            return refused(format!("{place}: {agent}: {text}"));
        }
        let connection_keys = connection_keys(kind);
        check_keys(object, &[&OWN_KEYS[..], connection_keys].concat(), place)?;
        let target = object.get("target");
        let new = connection_keys.iter().any(|key| object.contains_key(*key));
        if target.is_some() && new {
            return refused(format!("{place}: give one way, not both: {}", ways(kind)));
        }
        if target.is_none() && !new {
            return refused(format!("{place}: needed: {}", ways(kind)));
        }
        let to = object.get("to").unwrap_or(&Value::Null);
        let mut cluster_place = None;
        if kind == "kubernetes" {
            let found = cluster_to(to).map_err(|error| InventoryError(format!("{place}: to: {error}")))?;
            cluster_place = Some(found);
        }
        let (mut connection, mut cluster_file, mut existing) = (None, None, None);
        match target {
            Some(target) => {
                let Some(target) = target.as_str() else {
                    let text = a_kind(kind);
                    return refused(format!(
                        "{place}: target: must be the name of {text} target of this file"
                    ));
                };
                let Some(holder) = self.held.names.get(target) else {
                    return refused(format!(
                        "{place}: target: there is no {kind} target \"{target}\" in this file"
                    ));
                };
                if *holder != kind {
                    let text = a_kind(kind);
                    return refused(format!(
                        "{place}: target: \"{target}\" is not {text} target: its kind is {holder}"
                    ));
                }
                // The jumps of the target are not known yet: an IPv6 address with them is refused once they are.
                if kind == "ssh" {
                    check_ssh_to(to, place, false)?;
                }
                existing = Some(target.to_owned());
            }
            None if kind == "ssh" => {
                let taken = self.take(kind, object, place, name)?;
                let mut made = ssh_connection(&taken.entry, place).map_err(|error| taken.rename(error))?;
                taken.restore(&mut made, false);
                check_ssh_to(to, place, made.contains_key("jumps"))?;
                connection = Some(made);
            }
            None => {
                // The kubeconfig says which cluster it is, so it is read first, from either place.
                let taken = self.take(kind, object, place, name)?;
                check_kubeconfig_path(taken.entry.get("kubeconfig"), place)?;
                let file = cluster_key(object).unwrap_or_default();
                // That cluster is a kubernetes target of the file: the entry goes through it.
                if let Some(same) = self.held.kubeconfigs.get(&file) {
                    return refused(format!(
                        "{place}: kubeconfig: it is the one of the kubernetes target \"{same}\": write \"target\": \"{same}\""
                    ));
                }
                let first = self.clusters.iter().find(|cluster| cluster.file == file);
                let but = first.and_then(|first| port_of(first.tunnel.get("localPort")?));
                let made = with_ports(self.seen_ports, &self.held.ports, but, |ports| {
                    kube_connection(&taken.entry, place, ports)
                });
                let mut made = made.map_err(|error| taken.rename(error))?;
                taken.restore(&mut made, false);
                let tunnel = made.get("tunnel").cloned().unwrap_or(Value::Null);
                match first {
                    Some(first) if js::stringify(&first.tunnel) != js::stringify(&tunnel) => {
                        return refused(format!(
                            "{place}: tunnel: must be the one of portforwards.kubernetes \"{}\", which has the same kubeconfig: they share one cluster",
                            first.name
                        ));
                    }
                    Some(_) => {}
                    None => self.clusters.push(NewCluster {
                        file: file.clone(),
                        name: name.to_owned(),
                        kubeconfig: made.get("kubeconfig").cloned().unwrap_or(Value::Null),
                        tunnel,
                    }),
                }
                cluster_file = Some(file);
                connection = Some(made);
            }
        }
        let local_port = match object.get("localPort") {
            None => None,
            Some(port) => Some(with_ports(self.seen_ports, &self.held.ports, None, |ports| {
                check_port(port, &format!("{place}: localPort"), ports)
            })?),
        };
        let description = object.get("description").and_then(Value::as_str).unwrap_or_default();
        Ok(Entry {
            name: name.to_owned(),
            written: raw.clone(),
            description: description.to_owned(),
            kind,
            to: to.as_str().unwrap_or_default().to_owned(),
            local_port,
            target: existing,
            cluster_file,
            connection,
            place: cluster_place,
            at: place.to_owned(),
            route: Object::new(),
            cluster: None,
        })
    }
}

/// The section of a file, before the targets are checked (`checkSection`): the ssh entries first, each list in the order
/// of the file. The names share `seen_names` with the targets of the file, and the ports share `seen_ports`.
pub(crate) fn check_section<'a>(
    raw: Option<&Value>,
    seen_names: &mut BTreeMap<String, String>,
    seen_ports: &mut BTreeSet<u16>,
    held: &Held<'a>,
    credentials: &mut CredentialRefs,
) -> Checked<Section<'a>> {
    let mut section = Section {
        written: held.written.clone(),
        ..Section::default()
    };
    let Some(raw) = raw else {
        return Ok(section);
    };
    let Some(raw) = raw.as_object() else {
        let kinds = FORWARD_KINDS.join(" and ");
        return refused(format!(
            "inventory: {SECTION_KEY}: must be an object with the lists {kinds}"
        ));
    };
    check_keys(raw, &FORWARD_KINDS, &format!("inventory: {SECTION_KEY}"))?;
    let mut entries = Vec::new();
    for kind in FORWARD_KINDS {
        let Some(list) = raw.get(kind) else {
            continue;
        };
        let label = format!("{SECTION_KEY}.{kind}");
        let Some(list) = list.as_array() else {
            return refused(format!("inventory: {label}: must be an array"));
        };
        for (i, entry) in list.iter().enumerate() {
            // An entry of the other list with the same name: said here, as `check_common` would call it a target.
            let name = entry.get("name").and_then(Value::as_str);
            if let Some((name, other)) = name.and_then(|name| Some((name, seen_names.get(name)?)))
                && *other != label
            {
                return refused(format!(
                    "{label} \"{name}\": name: duplicate name: {other} already has an entry of this name"
                ));
            }
            let place = check_common(&label, entry, i, seen_names)?;
            let (Some(object), Some(name)) = (entry.as_object(), name) else {
                return refused(format!("{place}: must be an object"));
            };
            if let Some(holder) = held.names.get(name) {
                return refused(format!(
                    "{place}: name: duplicate name: \"{holder}\" already has a target of this name"
                ));
            }
            let mut checking = Checking {
                seen_ports,
                held,
                clusters: &mut section.clusters,
                credentials,
            };
            entries.push(checking.entry(kind, entry, object, name, &place)?);
        }
    }
    section.entries = entries;
    Ok(section)
}

// The route of an entry through ssh: the connection of the server, with no jumps as [].
fn ssh_route(server: &Object) -> Object {
    let mut route = Object::new();
    route.insert("host".into(), server.get("host").cloned().unwrap_or(Value::Null));
    let jumps = server.get("jumps").filter(|jumps| !jumps.is_null());
    route.insert("jumps".into(), jumps.cloned().unwrap_or_else(|| json!([])));
    for key in ["identityFile", "options", "passwordEnv"] {
        if let Some(value) = server.get(key) {
            route.insert(key.into(), value.clone());
        }
    }
    route
}

// Whether an entry or a tunnel, as written, holds an old field of a shared connection.
fn wrote_old(written: Option<&Value>) -> bool {
    written.is_some_and(|written| written.get("identityFile").is_some() || written.get("passwordEnv").is_some())
}

/// The settings of a shared connection as a refusal names them: the old fields where one side wrote one, else the keys
/// of credentials. `prefix` is "tunnel." for a tunnel.
pub(crate) fn shared_names(old: bool, prefix: &str) -> [String; 3] {
    let names = if old {
        ["identityFile", "options", "passwordEnv"]
    } else {
        ["credentials.identityFile", "options", "credentials.password"]
    };
    names.map(|name| {
        if old {
            name.to_owned()
        } else {
            format!("{prefix}{name}")
        }
    })
}

/// The connection settings of the first route to each first server.
#[derive(Default)]
pub(crate) struct SharedRoutes(BTreeMap<String, SharedRoute>);

struct SharedRoute {
    fields: String,
    password: Value,
    old: bool,
}

/// Every route to one first server shares one connection, so each must give the identityFile, options and passwordEnv of
/// the first route to that host, or leave them out as it did (`checkSharedRoute`). `said(old)` is the refusal.
pub(crate) fn check_shared_route(
    route: &Object,
    seen: &mut SharedRoutes,
    said: impl FnOnce(bool) -> String,
    written: Option<&Value>,
) -> Checked<()> {
    let field = |key: &str| route.get(key).cloned().unwrap_or(Value::Null);
    let options = route.get("options").cloned().unwrap_or_else(|| json!([]));
    let password = field("passwordEnv");
    let fields = js::stringify(&json!([field("identityFile"), options, password]));
    let host = js::to_text(&field("host"));
    let Some(first) = seen.0.get(&host) else {
        let old = wrote_old(written);
        seen.0.insert(host, SharedRoute { fields, password, old });
        return Ok(());
    };
    if first.fields == fields {
        return Ok(());
    }
    // An old passwordEnv "P" reads the variable P, then a command, the store or a question; a secret "P" the store or a
    // question only: they can give two values for one connection, so they are not the same.
    let both = [first.password.as_str(), password.as_str()];
    let older = both
        .into_iter()
        .flatten()
        .find(|name| both.contains(&Some(format!("secret {name}").as_str())));
    let why = older.map_or_else(String::new, |older| {
        format!(
            ". The old field with \"{older}\" and the secret \"{older}\" are not the same: the old field reads the variable first"
        )
    });
    refused(format!("{}{why}", said(first.old || wrote_old(written))))
}

// The refusal of the same-server rule for an entry: one with a new server gives the fields itself; one through a target
// does not, so its text names that target.
fn forward_shared(place: &str, target: Option<&str>, old: bool) -> String {
    let [identity_file, options, password] = shared_names(old, "");
    match target {
        None => format!(
            "{place}: every port forward and every tunnel through one first server must give the same {identity_file}, {options} and {password}, or none (they share one connection)"
        ),
        Some(target) => format!(
            "{place}: target: the ssh target \"{target}\" gives other {identity_file}, {options} or {password} than another port forward or tunnel through its first server; they share one connection, so give them the same ones"
        ),
    }
}

/// The routes of the entries once the ssh and kubernetes targets are checked (`settleForwards`): `ssh` is the list of
/// the checked ssh targets.
pub(crate) fn settle_forwards(section: &mut Section<'_>, ssh: &[Value], seen: &mut SharedRoutes) -> Checked<()> {
    let Section {
        entries,
        clusters,
        written,
    } = section;
    for entry in entries {
        if entry.kind == "ssh" {
            let target = entry.target.as_deref();
            let server = entry.connection.as_ref().or_else(|| {
                let named = |t: &&Value| t.get("name").and_then(Value::as_str) == target;
                ssh.iter().find(named)?.as_object()
            });
            entry.route = server.map(ssh_route).unwrap_or_default();
            if target.is_some() {
                let jumped = entry.route.get("jumps").and_then(Value::as_array);
                let jumped = jumped.is_some_and(|jumps| !jumps.is_empty());
                check_ssh_to(&entry.to.as_str().into(), &entry.at, jumped)?;
            }
            let as_written = match target {
                None => Some(&entry.written),
                Some(target) => written.get(target).copied(),
            };
            check_shared_route(
                &entry.route,
                seen,
                |old| forward_shared(&entry.at, target, old),
                as_written,
            )?;
            entry.cluster = None;
            continue;
        }
        let new = |cluster: &&NewCluster| Some(&cluster.file) == entry.cluster_file.as_ref();
        let name = entry.target.clone().or_else(|| {
            let found = clusters.iter().find(new)?;
            Some(found.name.clone())
        });
        let name = name.unwrap_or_default();
        let mut route = Object::new();
        route.insert("host".into(), format!("{CLUSTER_HOST}{name}").into());
        route.insert("jumps".into(), json!([]));
        let mut cluster = Object::new();
        cluster.insert("kubernetes".into(), name.into());
        if let Some(place) = &entry.place {
            cluster.extend(place.to_object());
        }
        entry.route = route;
        entry.cluster = Some(cluster);
    }
    Ok(())
}

// The host and port that a kind of ADDRESS_KINDS takes from "to": an IPv6 address without its brackets.
fn address_of(to: &str) -> (String, Value) {
    let (host, port) = to.rsplit_once(':').unwrap_or((to, ""));
    let host = host.strip_prefix('[').map_or(host, |inner| {
        let mut inner = inner.chars();
        inner.next_back();
        inner.as_str()
    });
    (host.to_owned(), port.parse::<u16>().map_or(Value::Null, Value::from))
}

// Whether a kind is brokered and reaches its service itself (`tunnelTo`).
fn takes_forward(kind: &dyn Kind) -> bool {
    kind.brokered() && matches!(kind.tunnel_way(), TunnelWay::Streams | TunnelWay::Listener)
}

/// The entry of a target with the field portforward, before its kind validates it (`takeForward`): the entry without the
/// field, with host and port from "to" for a kind of `ADDRESS_KINDS`, and the checked entry that it names.
pub(crate) fn take_forward<'a>(
    kind: &dyn Kind,
    entry: Object,
    place: &str,
    section: &'a Section<'_>,
) -> Checked<(Object, Option<&'a Entry>)> {
    let Some(name) = entry.get(FORWARD_KEY) else {
        return Ok((entry, None));
    };
    let name = name.clone();
    let key = kind.names().key;
    if !takes_forward(kind) {
        return refused(format!("{place}: this kind cannot use a portforward"));
    }
    let mut own = entry;
    own.shift_remove(FORWARD_KEY);
    if own.contains_key("tunnel") {
        return refused(format!("{place}: portforward and tunnel cannot be used together"));
    }
    let Some(name) = name.as_str() else {
        return refused(format!(
            "{place}: portforward: must be the name of an entry of the {SECTION_KEY} section"
        ));
    };
    let Some(forward) = section.entry(name) else {
        return refused(format!(
            "{place}: portforward: there is no entry \"{name}\" in the {SECTION_KEY} section of this file"
        ));
    };
    if !ADDRESS_KINDS.contains(&key) || own.contains_key("uriEnv") {
        return Ok((own, Some(forward)));
    }
    if own.contains_key("host") || own.contains_key("port") {
        return refused(format!(
            "{place}: host and port come from portforward {name}; leave them out"
        ));
    }
    let (host, port) = address_of(&forward.to);
    own.insert("host".into(), host.into());
    own.insert("port".into(), port);
    Ok((own, Some(forward)))
}

/// Runs the validate of the kind, so that a refusal of the host or the port, which come from "to", names the entry and
/// not a field that the owner did not write (`validateForwarded`).
pub(crate) fn validate_forwarded(
    kind: &dyn Kind,
    own: &Object,
    place: &str,
    ctx: &mut ValidateCtx<'_>,
    forward: Option<&Entry>,
) -> Checked<Object> {
    let checked = kind.validate(own, place, ctx);
    let (Some(forward), Err(error)) = (forward, &checked) else {
        return checked;
    };
    let fields = [format!("{place}: host"), format!("{place}: port")];
    if !fields.iter().any(|start| error.0.starts_with(start.as_str())) {
        return checked;
    }
    let rest = error.0.get(place.len() + 2..).unwrap_or_default();
    refused(format!(
        "{place}: portforward {}: its \"to\" cannot be used by this kind: {rest}",
        forward.name
    ))
}

/// For a kind that keeps its own address: that address, when it is known without a secret, must be the one of "to", in
/// any letter case (`checkForwardAddress`).
pub(crate) fn check_forward_address(kind: &dyn Kind, target: &Object, place: &str, forward: &Entry) -> Checked<()> {
    if ADDRESS_KINDS.contains(&kind.names().key) {
        return Ok(());
    }
    match kind.tunnel_to(target, &Env::default()) {
        Ok(address) if js::lower(&address) != js::lower(&forward.to) => refused(format!(
            "{place}: its address is not the one of portforward {}",
            forward.name
        )),
        _ => Ok(()),
    }
}

/// One entry as the screens may show it: never "to", a host, a kubeconfig or the route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forward {
    pub name: String,
    pub description: String,
    pub local_port: Option<u16>,
    /// "ssh" or "kubernetes".
    pub kind: &'static str,
    /// The name of its target, or None for a new server or cluster.
    pub target: Option<String>,
    /// The name of the cluster it goes through.
    pub cluster: Option<String>,
    /// The "KIND:NAME" of each target that uses it.
    pub used_by: Vec<String>,
}

impl Forward {
    /// The object of the JavaScript, with its keys in the same order.
    pub fn to_object(&self) -> Object {
        let value = json!({
            "name": self.name, "description": self.description, "localPort": self.local_port, "kind": self.kind,
            "target": self.target, "cluster": self.cluster, "usedBy": self.used_by,
        });
        value.as_object().cloned().unwrap_or_default()
    }
}

/// The entries of one inventory, kept beside its targets.
#[derive(Default)]
pub(crate) struct Forwards {
    pub(crate) list: Vec<Forward>,
    // "KIND:NAME" of a target and the name of its entry.
    pub(crate) by_target: Vec<(String, String)>,
    // The connection of each new cluster: its name, kubeconfig and tunnel.
    pub(crate) clusters: Vec<Object>,
}

/// Keeps the entries: `uses` holds "KIND:NAME" of each target with the entry it uses (`keepForwards`).
pub(crate) fn keep_forwards(section: &Section<'_>, uses: Vec<(String, String)>) -> Forwards {
    let used_by = |name: &str| {
        let used = uses.iter().filter(|(_, entry)| entry == name);
        used.map(|(target, _)| target.clone()).collect()
    };
    let list = section.entries.iter().map(|entry| Forward {
        name: entry.name.clone(),
        description: entry.description.clone(),
        local_port: entry.local_port,
        kind: entry.kind,
        target: entry.target.clone(),
        cluster: entry
            .cluster
            .as_ref()
            .and_then(|cluster| cluster.get("kubernetes")?.as_str().map(str::to_owned)),
        used_by: used_by(&entry.name),
    });
    let list = list.collect();
    let clusters = section.clusters.iter().map(|cluster| {
        let mut kept = Object::new();
        kept.insert("name".into(), cluster.name.as_str().into());
        kept.insert("kubeconfig".into(), cluster.kubeconfig.clone());
        kept.insert("tunnel".into(), cluster.tunnel.clone());
        kept
    });
    Forwards {
        list,
        by_target: uses,
        clusters: clusters.collect(),
    }
}

impl Forwards {
    /// The files of the new clusters, which no local target may reach: the kubeconfig of each, and the key file and the
    /// known hosts files of its tunnel.
    pub(crate) fn cluster_files(&self) -> Vec<String> {
        let mut files = Vec::new();
        for cluster in &self.clusters {
            let tunnel = cluster.get("tunnel");
            let of_tunnel = |key| tunnel.and_then(|tunnel| tunnel.get(key));
            let written = [cluster.get("kubeconfig"), of_tunnel("identityFile")];
            files.extend(
                written
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned),
            );
            files.extend(known_hosts_files(of_tunnel("options").unwrap_or(&Value::Null)));
        }
        files
    }

    /// Each entry without localPort that no target uses (`forwardWarnings`).
    pub(crate) fn warnings(&self) -> Vec<String> {
        let idle = self
            .list
            .iter()
            .filter(|f| f.local_port.is_none() && f.used_by.is_empty());
        idle.map(|f| {
            format!(
                "{SECTION_KEY}.{} \"{}\": no target uses it and it has no localPort, so it does nothing",
                f.kind, f.name
            )
        })
        .collect()
    }
}

const HIDDEN: &str = "<hidden>";

// A plain word with a little punctuation around it, a page of the docs, the log of the forwards of a cluster, or "|".
fn is_shown(word: &str) -> bool {
    let name = |text: &str| {
        !text.is_empty()
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    let inner = word
        .trim_start_matches(['(', '[', '{', '<', '"', '\''])
        .trim_end_matches([')', ']', '}', '>', '.', ',', ';', ':', '!', '?', '"', '\'']);
    let plain = inner.len() <= 64 && name(inner) && !inner.starts_with(['-', '_']) && !inner.ends_with(['-', '_']);
    let one_off = word.strip_suffix(['.', ',', ';', ':']).unwrap_or(word);
    let page = word.strip_prefix("docs/").is_some_and(|rest| {
        let rest = rest.strip_prefix("kinds/").unwrap_or(rest);
        let rest = rest.strip_suffix(['.', ',', ';', ':']).unwrap_or(rest);
        rest.strip_suffix(".md")
            .is_some_and(|page| name(page) && !page.contains('_'))
    });
    let log = one_off
        .strip_prefix("fwd-")
        .and_then(|rest| rest.strip_suffix(".log"))
        .is_some_and(name);
    plain || page || log || word == "|"
}

// A word after which the next one may name a place.
fn names_a_place(word: &str) -> bool {
    const NAMING: [&str; 13] = [
        "to", "host", "hostname", "server", "for", "at", "by", "via", "from", "lookup", "address", "added", "resolve",
    ];
    let letters: String = word.chars().filter(char::is_ascii_alphabetic).collect();
    NAMING.contains(&letters.to_ascii_lowercase().as_str())
}

// A small word of the fixed texts of ksproxy.
fn is_small_word(word: &str) -> bool {
    const SMALL: [&str; 11] = [
        "is", "are", "was", "not", "no", "the", "a", "an", "its", "this", "project",
    ];
    let word = word.to_ascii_lowercase();
    SMALL.contains(&word.as_str()) || word == "check" || word == "protect"
}

// The text behind the heads that ksproxy itself puts before the text of a missing secret of a route.
fn after_route_heads(text: &str) -> &str {
    let forwards = text.strip_prefix("the forwards of ").and_then(|rest| {
        let (name, rest) = rest.split_once(": ")?;
        let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
        (!name.is_empty() && name.bytes().all(plain)).then_some(rest)
    });
    let text = forwards.unwrap_or(text);
    text.strip_prefix("ssh tunnel: ").unwrap_or(text)
}

/// A text about the route of a port forward, such as what ssh said when its connection failed, as it may be shown: each
/// word that is not a plain word is hidden, and so is the word after one that may name a place (`hideRoute`).
pub fn hide_route(text: &str) -> String {
    // The text of a missing secret or variable holds no part of a route: it is shown as it is.
    if refs::not_set_name(after_route_heads(text)).is_some() {
        return text.to_owned();
    }
    let mut said: Vec<&str> = Vec::new();
    let mut naming = false;
    for word in js::split_space(text).into_iter().filter(|word| !word.is_empty()) {
        let hide = (naming && !is_small_word(word)) || !is_shown(word);
        naming = names_a_place(word);
        if !hide {
            said.push(word);
        } else if said.last() != Some(&HIDDEN) {
            said.push(HIDDEN);
        }
    }
    said.join(" ")
}

/// The text of a route as it may be shown: `hide_route` for the route of a port forward, else as it is (`routeSaid`).
pub fn route_said(route: &Object, text: &str) -> String {
    if route.contains_key("forward") {
        hide_route(text)
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
mod tests;
