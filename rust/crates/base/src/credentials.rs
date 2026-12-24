//! src/credentials.js (`credentialRefs`): the object `credentials` of an entry. Before a kind checks an entry, each key is
//! written into the field that the kind reads, with a placeholder where that field names a variable; after the check the
//! placeholder gives way to the reference of the source. `checkSource` of src/secret-sources.js is here too.
//! `secretNameOf`, `isPlainUser` and `shownRef` are in `refs`.

use crate::Object;
use crate::checks::{Checked, InventoryError, absolute_path, header_place, is_secret_name, is_session_variable};
use crate::js;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fmt;

/// Where the value of a reference comes from.
#[derive(Clone, PartialEq, Eq)]
pub enum Source {
    Secret(String),
    Env(String),
    File(String),
    Bash(String),
    /// A plain user name of `credentials.user`, which is no secret.
    Plain(String),
}

// A line of bash can hold a secret.
impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Source::Secret(key) => write!(f, "Secret({key:?})"),
            Source::Env(key) => write!(f, "Env({key:?})"),
            Source::File(path) => write!(f, "File({path:?})"),
            Source::Bash(_) => f.write_str("Bash(***)"),
            Source::Plain(user) => write!(f, "Plain({user:?})"),
        }
    }
}

impl Source {
    fn word(&self) -> &'static str {
        match self {
            Source::Secret(_) => "secret",
            Source::Env(_) => "env",
            Source::File(_) => "file",
            Source::Bash(_) => "bash",
            Source::Plain(_) => "user",
        }
    }

    // The name of a secret or env source.
    fn variable(&self) -> Option<&str> {
        match self {
            Source::Secret(key) | Source::Env(key) => Some(key),
            _ => None,
        }
    }
}

fn refused<T>(text: String) -> Checked<T> {
    Err(InventoryError(text))
}

/// The check of a source object: `{ from: "secret" | "env" | "file", key }` or `{ from: "bash", args }`. `at` starts
/// its messages; `holds` is what the value would be.
pub fn check_source(raw: &Value, at: &str, holds: &str) -> Checked<Source> {
    let Some(raw) = raw.as_object() else {
        return refused(format!("{at} must be {{ from, key }}, never the {holds} itself"));
    };
    let from = raw.get("from").and_then(Value::as_str);
    let Some(from @ ("secret" | "env" | "file" | "bash")) = from else {
        return refused(format!("{at}: from: must be \"secret\", \"env\", \"file\" or \"bash\""));
    };
    let field = if from == "bash" { "args" } else { "key" };
    let Some(value) = raw.get(field).filter(|_| raw.len() == 2) else {
        return refused(format!(
            "{at}: with \"from\": \"{from}\", the keys must be exactly \"from\" and \"{field}\""
        ));
    };
    if from == "bash" {
        let one_line = |text: &&str| !js::trim(text).is_empty() && !text.contains(['\r', '\n', '\0']);
        return match value.as_str().filter(one_line) {
            Some(line) => Ok(Source::Bash(line.to_owned())),
            None => refused(format!("{at}: args: must be one line that is not empty")),
        };
    }
    if from == "file" {
        let file = absolute_path(value, &format!("{at}: key"))?;
        if file.contains(|c: char| c < ' ' || c == '\u{7f}') {
            return refused(format!("{at}: key: may not contain a control character"));
        }
        return Ok(Source::File(file));
    }
    match value
        .as_str()
        .filter(|name| is_secret_name(name) && !is_session_variable(name))
    {
        Some(name) if from == "secret" => Ok(Source::Secret(name.to_owned())),
        Some(name) => Ok(Source::Env(name.to_owned())),
        None => refused(format!(
            "{at}: key: must be a name of capitals, digits and \"_\", at most 64, that does not start with a digit or KSPROXY_ and is not a variable the session needs, such as PATH"
        )),
    }
}

/// What a reference stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub source: Source,
    /// The field, such as `credentials.password`, where it was first written.
    pub field: String,
    /// The field by the name that asks, in the order in which they asked.
    pub fields: Vec<(String, String)>,
    /// The value is a whole file, which no one-line question can ask for.
    pub whole: bool,
}

/// The references of one inventory.
#[derive(Debug, Default)]
pub struct CredentialRefs {
    /// The names that the inventory's `secrets` give a command.
    pub commands: Vec<String>,
    /// Each reference and what it stands for, in the order of their first use.
    pub refs: Vec<(String, Reference)>,
    /// The paths of every file source.
    pub files: Vec<String>,
    /// The warnings for old fields, by "kind:name" of an entry.
    pub warnings: Vec<(String, Vec<String>)>,
    // The reference of each source without a name, by its key, and how many sources each word and key has.
    texts: Vec<(String, Source, String)>,
    counts: HashMap<String, u32>,
    placeholders: u32,
}

// One source that stands in the entry, and where the kind may put its placeholder.
struct Written {
    placeholder: String,
    reference: String,
    // Each is the last keys of a place in the object that the kind gives.
    targets: Vec<Vec<String>>,
    tunnel: bool,
    source: Source,
    key: String,
}

/// What `take` gives.
pub struct Taken {
    /// The entry as the kind checks it.
    pub entry: Object,
    /// The old fields of the entry, with their new form.
    pub warnings: Vec<String>,
    kind: String,
    place: String,
    raw: Object,
    // Whether `credentials` or a source in `env` were written.
    touched: bool,
    written: Vec<Written>,
    // The fields that were filled, each with the key of `credentials` that filled it.
    used: Vec<(String, String)>,
}

impl fmt::Debug for Taken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Taken")
            .field("place", &self.place)
            .field("entry", &"***")
            .field("warnings", &self.warnings.len())
            .finish_non_exhaustive()
    }
}

// The keys of `credentials` that fill one field of the entry, by kind.
fn field_keys(kind: &str) -> Option<&'static [(&'static str, &'static str)]> {
    const SQL: &[(&str, &str)] = &[("uri", "uriEnv"), ("user", "userEnv"), ("password", "passwordEnv")];
    Some(match kind {
        "ssh" => &[("password", "passwordEnv"), ("identityFile", "identityFile")],
        "kubernetes" => &[("kubeconfig", "kubeconfig")],
        "postgres" | "mysql" | "redis" => SQL,
        "cassandra" | "mssql" | "oracle" => &[("user", "userEnv"), ("password", "passwordEnv")],
        "mongodb" => &[("uri", "uriEnv")],
        "elasticsearch" => &[
            ("user", "userEnv"),
            ("password", "passwordEnv"),
            ("apiKey", "apiKeyEnv"),
        ],
        "rabbitmq" => &[("user", "userEnv"), ("password", "passwordEnv")],
        "kafka" => &[("clientConfig", "clientConfig")],
        "mcp" => &[("token", "tokenEnv"), ("user", "userEnv")],
        "reviewer" => &[("apiKey", "keyEnv")],
        _ => return None,
    })
}

// The keys of `credentials` that make another field: auth of an http target, and the header values.
fn other_keys(kind: &str) -> Option<&'static [&'static str]> {
    match kind {
        "http" => Some(&["token", "scheme", "user", "password", "headers"]),
        "mcp" => Some(&["headers"]),
        _ => None,
    }
}

const FILE_KEYS: [&str; 3] = ["kubeconfig", "identityFile", "clientConfig"];
const TUNNEL_FIELDS: [(&str, &str); 2] = [("password", "passwordEnv"), ("identityFile", "identityFile")];
const MAX_USER: usize = 256;

// What a key holds, for the refusal of a plain text in its place.
fn holds(key: &str) -> &'static str {
    match key {
        "uri" => "connection string",
        "password" => "password",
        "apiKey" => "API key",
        "token" => "token",
        "user" => "user name",
        "kubeconfig" => "kubeconfig",
        "identityFile" => "key file",
        "clientConfig" => "client file",
        _ => "value",
    }
}

// The names of a target and a route that hold the name of a variable, by the field of the entry that was written.
fn validated(field: &str) -> Vec<Vec<String>> {
    let names: &[&str] = match field {
        "userEnv" => &["userEnv", "basicUserEnv"],
        "passwordEnv" => &["passwordEnv", "basicPasswordEnv"],
        _ => return vec![vec![field.to_owned()]],
    };
    names.iter().map(|name| vec![(*name).to_owned()]).collect()
}

fn plain_user_kind(kind: &str) -> bool {
    matches!(kind, "postgres" | "mysql" | "cassandra" | "mssql" | "oracle")
}

// The text of a string field of an object.
fn text<'a>(object: &'a Object, key: &str) -> Option<&'a str> {
    object.get(key).and_then(Value::as_str)
}

// One call of `take`.
struct Take<'a> {
    refs: &'a mut CredentialRefs,
    about: &'a str,
    taken: Taken,
}

// Where a source is written: the field of the message, the places where the kind may put it, and its sort.
struct Spot<'a> {
    field: &'a str,
    targets: Vec<Vec<String>>,
    tunnel: bool,
    whole: bool,
}

impl CredentialRefs {
    pub fn new(commands: Vec<String>) -> Self {
        CredentialRefs {
            commands,
            ..Self::default()
        }
    }

    /// Takes one entry of a kind (or a reviewer, kind "reviewer"); `place` starts its messages and `about` is the name
    /// that a lookup gives for it.
    pub fn take(&mut self, kind: &str, raw: &Object, place: &str, about: &str) -> Checked<Taken> {
        let taken = Taken {
            entry: raw.clone(),
            warnings: Vec::new(),
            kind: kind.to_owned(),
            place: place.to_owned(),
            raw: raw.clone(),
            touched: false,
            written: Vec::new(),
            used: Vec::new(),
        };
        let mut take = Take {
            refs: self,
            about,
            taken,
        };
        take.warn_old();
        if raw.contains_key("credentials") && (field_keys(kind).is_some() || other_keys(kind).is_some()) {
            take.taken.touched = true;
            take.own()?;
        }
        let tunnel = take.taken.entry.get("tunnel").and_then(Value::as_object);
        if tunnel.is_some_and(|tunnel| tunnel.contains_key("credentials")) {
            take.taken.touched = true;
            take.tunnel_keys()?;
        }
        if matches!(kind, "command" | "mcp") {
            take.env()?;
        }
        take.one_source_each()?;
        Ok(take.taken)
    }

    /// Keeps the warnings of an entry under `id`.
    pub fn keep(&mut self, id: &str, warnings: Vec<String>) {
        if warnings.is_empty() {
            return;
        }
        match self.warnings.iter_mut().find(|(known, _)| known == id) {
            Some(entry) => entry.1 = warnings,
            None => self.warnings.push((id.to_owned(), warnings)),
        }
    }

    // The reference of a source that stands in `field`, the same for the same source and key.
    fn reference_of(&mut self, source: &Source, field: &str) -> String {
        if let Some(name) = source.variable() {
            return format!("{} {name}", source.word());
        }
        // The key alone, without what holds it, so that one password of a target and of its tunnel is one reference.
        let key = field.strip_prefix("tunnel.").unwrap_or(field);
        let key = key.strip_prefix("credentials.").unwrap_or(field);
        let known = self.texts.iter().find(|(k, s, _)| k == key && s == source);
        if let Some((.., reference)) = known {
            return reference.clone();
        }
        let word = format!("{} ({key}", source.word());
        let count = self.counts.entry(word.clone()).or_default();
        *count += 1;
        let number = if *count == 1 {
            String::new()
        } else {
            format!(" {count}")
        };
        let reference = format!("{word}{number})");
        self.texts.push((key.to_owned(), source.clone(), reference.clone()));
        reference
    }

    fn add(&mut self, source: &Source, field: &str, about: &str, whole: bool) -> String {
        let name = self.reference_of(source, field);
        if !self.refs.iter().any(|(known, _)| *known == name) {
            let reference = Reference {
                source: source.clone(),
                field: field.to_owned(),
                fields: Vec::new(),
                whole: false,
            };
            self.refs.push((name.clone(), reference));
            if let Source::File(path) = source {
                self.files.push(path.clone());
            }
        }
        if let Some((_, reference)) = self.refs.iter_mut().find(|(known, _)| *known == name) {
            match reference.fields.iter_mut().find(|(asked, _)| asked == about) {
                Some(asked) => field.clone_into(&mut asked.1),
                None => reference.fields.push((about.to_owned(), field.to_owned())),
            }
            reference.whole |= whole;
        }
        name
    }
}

impl Take<'_> {
    fn refuse<T>(&self, what: &str) -> Checked<T> {
        refused(format!("{}: {what}", self.taken.place))
    }

    fn both<T>(&self, old: &str, field: &str) -> Checked<T> {
        self.refuse(&format!("give {old} or {field}, not both"))
    }

    fn source_at(&self, value: &Value, field: &str, holds: &str) -> Checked<Source> {
        check_source(value, &format!("{}: {field}", self.taken.place), holds)
    }

    // The placeholder that the field gets for a source: the variable's name of secret and env, so that a rule about the
    // name holds, else a name of no variable. A whole file stands in a field of a path, so its placeholder is one.
    fn place(&mut self, source: Source, spot: Spot<'_>) -> Value {
        // A lookup of a tunnel asks under its label: that of a port forward is its own name.
        let about = if spot.tunnel && !self.about.starts_with("portforward ") {
            format!("the tunnel of {}", self.about)
        } else {
            self.about.to_owned()
        };
        let reference = self.refs.add(&source, spot.field, &about, spot.whole);
        self.refs.placeholders += 1;
        let number = self.refs.placeholders;
        let placeholder = if spot.whole {
            format!("/KSREF_{number}")
        } else {
            source
                .variable()
                .map_or_else(|| format!("KSREF_{number}"), str::to_owned)
        };
        let key = spot.field.rsplit('.').next().unwrap_or(spot.field).to_owned();
        self.taken.written.push(Written {
            placeholder: placeholder.clone(),
            reference,
            targets: spot.targets,
            tunnel: spot.tunnel,
            source,
            key,
        });
        placeholder.into()
    }

    // What to write in place of an old field that names the variable `name`.
    fn new_form(&self, name: &str) -> String {
        if self.refs.commands.iter().any(|known| known == name) {
            "{ \"from\": \"bash\", \"args\": \"...\" }".to_owned()
        } else {
            format!("{{ \"from\": \"secret\", \"key\": \"{name}\" }}")
        }
    }

    fn old(&mut self, field: &str, text: &str) {
        self.taken.warnings.push(format!("{field} is old; write {text}"));
    }

    // The old fields of the entry, each with the key that replaces it. A value of another type is left to the kind.
    fn warn_old(&mut self) {
        let entry = self.taken.raw.clone();
        let kind = self.taken.kind.clone();
        let inside = |key: &str, value: &str| format!("\"credentials\": {{ \"{key}\": {value} }}");
        let in_tunnel = |key: &str, value: &str| format!("\"tunnel\": {{ {} }}", inside(key, value));
        const FILE: &str = "{ \"from\": \"file\", \"key\": \"...\" }";
        for (key, field) in field_keys(&kind).unwrap_or_default() {
            let Some(value) = text(&entry, field) else {
                continue;
            };
            let written = if FILE_KEYS.contains(key) {
                FILE.to_owned()
            } else {
                self.new_form(value)
            };
            self.old(field, &inside(key, &written));
        }
        if plain_user_kind(&kind) && entry.contains_key("user") {
            self.old("user", &inside("user", "\"...\""));
        }
        if kind == "http"
            && let Some(auth) = entry.get("auth").and_then(Value::as_object)
        {
            self.warn_auth(auth);
        }
        // A header name is not repeated: it is a part of how the target is reached, which start never shows.
        if other_keys(&kind).is_some_and(|keys| keys.contains(&"headers"))
            && let Some(headers) = entry.get("secretHeaders").and_then(Value::as_object)
        {
            let listed: Vec<String> = headers
                .values()
                .filter_map(Value::as_str)
                .enumerate()
                .map(|(i, value)| format!("\"HEADER{}\": {}", i + 1, self.new_form(value)))
                .collect();
            self.old(
                "secretHeaders",
                &inside("headers", &format!("{{ {} }}", listed.join(", "))),
            );
        }
        if let Some(tunnel) = entry.get("tunnel").and_then(Value::as_object) {
            if let Some(name) = text(tunnel, "passwordEnv") {
                let written = in_tunnel("password", &self.new_form(name));
                self.old("tunnel.passwordEnv", &written);
            }
            if text(tunnel, "identityFile").is_some() {
                self.old("tunnel.identityFile", &in_tunnel("identityFile", FILE));
            }
        }
    }

    fn warn_auth(&mut self, auth: &Object) {
        let inside = |key: &str, value: &str| format!("\"credentials\": {{ \"{key}\": {value} }}");
        for (field, key) in [
            ("bearerEnv", "token"),
            ("basicUserEnv", "user"),
            ("basicPasswordEnv", "password"),
        ] {
            if let Some(name) = text(auth, field) {
                let written = inside(key, &self.new_form(name));
                self.old(&format!("auth.{field}"), &written);
            }
        }
        if let Some(name) = text(auth, "headerEnv") {
            let written = inside("headers", &format!("{{ \"HEADER\": {} }}", self.new_form(name)));
            self.old("auth.headerEnv", &written);
        }
        if let Some(name) = text(auth, "tokenEnv") {
            let scheme = auth.get("scheme").map_or_else(|| "undefined".to_owned(), js::stringify);
            let written = format!(
                "\"credentials\": {{ \"scheme\": {scheme}, \"token\": {} }}",
                self.new_form(name)
            );
            self.old("auth.tokenEnv", &written);
        }
    }

    // One key that fills one field of `fields`; `holder` is the entry, or its tunnel, as it is so far.
    fn fill(&mut self, holder: &Object, key: &str, field: &str, value: &Value, at: &str) -> Checked<(String, Value)> {
        let name = format!("{at}credentials.{key}");
        if holder.contains_key(field) {
            return self.both(&format!("{at}{field}"), &name);
        }
        self.taken.used.push((format!("{at}{field}"), name.clone()));
        let tunnel = !at.is_empty();
        if FILE_KEYS.contains(&key) {
            let source = self.source_at(value, &name, holds(key))?;
            // The path as written, which the kind checks and expands as it does the old field.
            let written = match source {
                Source::File(_) => value.get("key").cloned().unwrap_or(Value::Null),
                _ => self.place(
                    source,
                    Spot {
                        field: &name,
                        targets: vec![vec![field.to_owned()]],
                        tunnel,
                        whole: true,
                    },
                ),
            };
            return Ok((field.to_owned(), written));
        }
        let plain = plain_user_kind(&self.taken.kind) && key == "user";
        let source = match value.as_str().filter(|user| key == "user" && !user.is_empty()) {
            Some(user) => {
                if plain_user_kind(&self.taken.kind) {
                    if holder.contains_key("user") {
                        return self.both("user", &name);
                    }
                    self.taken.used.push(("user".to_owned(), name));
                    return Ok(("user".to_owned(), user.into()));
                }
                let printable = user.chars().all(|c| c >= ' ' && !('\u{7f}'..='\u{9f}').contains(&c));
                if js::len(user) > MAX_USER || !printable {
                    return self.refuse(&format!("{name}: a user name is 1 to {MAX_USER} printable characters"));
                }
                Source::Plain(user.to_owned())
            }
            None => self.source_at(value, &name, holds(key))?,
        };
        if plain && holder.contains_key("user") {
            return self.both("user", &name);
        }
        let spot = Spot {
            field: &name,
            targets: validated(field),
            tunnel,
            whole: false,
        };
        Ok((field.to_owned(), self.place(source, spot)))
    }

    fn object_at<'v>(&self, value: &'v Value, name: &str) -> Checked<&'v Object> {
        value
            .as_object()
            .map_or_else(|| self.refuse(&format!("{name}: must be an object")), Ok)
    }

    fn keys_of(&self, given: &Object, allowed: &[&str], name: &str) -> Checked<()> {
        if given.keys().all(|key| allowed.contains(&key.as_str())) {
            return Ok(());
        }
        self.refuse(&format!("{name}: the keys here are {}", allowed.join(", ")))
    }

    fn own(&mut self) -> Checked<()> {
        let kind = self.taken.kind.clone();
        let raw = self.taken.raw.get("credentials").cloned().unwrap_or(Value::Null);
        let given = self.object_at(&raw, "credentials")?;
        let single = field_keys(&kind).unwrap_or_default();
        let mut allowed: Vec<&str> = single.iter().map(|(key, _)| *key).collect();
        for key in other_keys(&kind).unwrap_or_default() {
            if !allowed.contains(key) {
                allowed.push(key);
            }
        }
        self.keys_of(given, &allowed, "credentials")?;
        self.taken.entry.shift_remove("credentials");
        for (key, field) in single {
            if let Some(value) = given.get(*key) {
                let holder = self.taken.entry.clone();
                let (field, written) = self.fill(&holder, key, field, value, "")?;
                self.taken.entry.insert(field, written);
            }
        }
        if kind == "http" {
            self.http_auth(given)?;
        }
        match given.get("headers") {
            Some(headers) => self.headers(headers),
            None => Ok(()),
        }
    }

    // credentials.headers: name to source, checked by the kind as secretHeaders.
    fn headers(&mut self, headers: &Value) -> Checked<()> {
        if self.taken.entry.contains_key("secretHeaders") {
            return self.both("secretHeaders", "credentials.headers");
        }
        self.taken
            .used
            .push(("secretHeaders".to_owned(), "credentials.headers".to_owned()));
        let Some(headers) = headers.as_object() else {
            return self.refuse("credentials.headers: must be an object of header names, each with { from, key }");
        };
        let mut out = Object::new();
        for (n, (name, value)) in headers.iter().enumerate() {
            let at = header_place("credentials.headers", name, n);
            let source = self.source_at(value, &at, "header value")?;
            let field = format!("credentials.headers[#{}]", n + 1);
            let spot = Spot {
                field: &field,
                targets: vec![vec!["secretHeaders".to_owned(), name.clone()]],
                tunnel: false,
                whole: false,
            };
            out.insert(name.clone(), self.place(source, spot));
        }
        self.taken.entry.insert("secretHeaders".to_owned(), out.into());
        Ok(())
    }

    // credentials.token (+ scheme), or credentials.user + password, of an http target, as its auth.
    fn http_auth(&mut self, given: &Object) -> Checked<()> {
        let [token, scheme, user, password] = ["token", "scheme", "user", "password"].map(|key| given.get(key));
        if token.is_none() && scheme.is_none() && user.is_none() && password.is_none() {
            return Ok(());
        }
        if self.taken.entry.contains_key("auth") {
            return self.both("auth", "credentials.token, credentials.user or credentials.password");
        }
        if scheme.and_then(Value::as_str).is_some_and(|s| js::lower(s) == "basic") {
            return self.refuse("credentials.scheme: Basic is sent by credentials.user and credentials.password");
        }
        if scheme.is_some() && token.is_none() {
            return self.refuse("credentials.scheme: needs credentials.token");
        }
        let used = |used: &mut Vec<(String, String)>, field: &str, key: &str| {
            used.push((field.to_owned(), format!("credentials.{key}")));
        };
        if let Some(token) = token {
            if user.is_some() || password.is_some() {
                return self.refuse("give credentials.token, or credentials.user and credentials.password, not both");
            }
            let source = self.source_at(token, "credentials.token", holds("token"))?;
            let bearer = scheme.is_none_or(|s| s == "Bearer");
            let field = if bearer { "bearerEnv" } else { "tokenEnv" };
            let spot = Spot {
                field: "credentials.token",
                targets: validated(field),
                tunnel: false,
                whole: false,
            };
            let placed = self.place(source, spot);
            let auth = match scheme.filter(|_| !bearer) {
                Some(scheme) => json!({"scheme": scheme, "tokenEnv": placed}),
                None => json!({"bearerEnv": placed}),
            };
            self.taken.entry.insert("auth".to_owned(), auth);
            if bearer {
                used(&mut self.taken.used, "auth.bearerEnv", "token");
            } else {
                used(&mut self.taken.used, "auth.scheme", "scheme");
                used(&mut self.taken.used, "auth.tokenEnv", "token");
            }
            return Ok(());
        }
        let (Some(user), Some(password)) = (user, password) else {
            return self.refuse("credentials.user and credentials.password must be given together");
        };
        let mut auth = Object::new();
        for (key, field, value) in [
            ("user", "basicUserEnv", user),
            ("password", "basicPasswordEnv", password),
        ] {
            let holder = self.taken.entry.clone();
            let (field, written) = self.fill(&holder, key, field, value, "")?;
            auth.insert(field, written);
        }
        self.taken.entry.insert("auth".to_owned(), auth.into());
        Ok(())
    }

    // tunnel.credentials of a target or a new cluster.
    fn tunnel_keys(&mut self) -> Checked<()> {
        let mut tunnel = self
            .taken
            .entry
            .get("tunnel")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let raw = tunnel.shift_remove("credentials").unwrap_or(Value::Null);
        let given = self.object_at(&raw, "tunnel.credentials")?;
        let allowed = TUNNEL_FIELDS.map(|(key, _)| key);
        self.keys_of(given, &allowed, "tunnel.credentials")?;
        for (key, field) in TUNNEL_FIELDS {
            if let Some(value) = given.get(key) {
                let (field, written) = self.fill(&tunnel.clone(), key, field, value, "tunnel.")?;
                tunnel.insert(field, written);
            }
        }
        self.taken.entry.insert("tunnel".to_owned(), tunnel.into());
        Ok(())
    }

    // env: a variable with a source object is written as fromEnv; fromEnv itself is the old field.
    fn env(&mut self) -> Checked<()> {
        let Some(env) = self.taken.entry.get("env").and_then(Value::as_object).cloned() else {
            return Ok(());
        };
        let mut out = Object::new();
        for (n, (name, value)) in env.iter().enumerate() {
            let Some(source) = value.as_object() else {
                out.insert(name.clone(), value.clone());
                continue;
            };
            let field = header_place("env", name, n);
            if !source.contains_key("from") {
                if let Some(variable) = text(source, "fromEnv") {
                    let written = format!(
                        "\"env\": {{ {}: {} }}",
                        js::stringify(&name.as_str().into()),
                        self.new_form(variable)
                    );
                    self.old(&format!("{field}.fromEnv"), &written);
                }
                out.insert(name.clone(), value.clone());
                continue;
            }
            self.taken.touched = true;
            let source = self.source_at(value, &field, "value")?;
            // A command target keeps the name alone under env, a local mcp server under fromEnv.
            let at = vec!["env".to_owned(), name.clone()];
            let spot = Spot {
                field: &field,
                targets: vec![at.clone(), [at, vec!["fromEnv".to_owned()]].concat()],
                tunnel: false,
                whole: false,
            };
            let placed = self.place(source, spot);
            out.insert(name.clone(), json!({"fromEnv": placed}));
        }
        self.taken.entry.insert("env".to_owned(), out.into());
        Ok(())
    }

    // Refuses one source for the two parts of one login, when at least one of them is written in credentials: two equal
    // sources, or a secret or env source with the variable of an old field. Two old fields keep the rules of their kind.
    fn one_source_each(&self) -> Checked<()> {
        // The name of a part, its source when `credentials` gives it, and its variable.
        let part = |key: &str| -> Option<(String, Option<&Source>, Option<&str>)> {
            let written = self.taken.written.iter().find(|item| !item.tunnel && item.key == key);
            if let Some(item) = written {
                return Some((format!("credentials.{key}"), Some(&item.source), item.source.variable()));
            }
            let field = match key {
                "user" => "userEnv",
                "password" => "passwordEnv",
                "uri" => "uriEnv",
                _ => "tokenEnv",
            };
            text(&self.taken.raw, field).map(|variable| (field.to_owned(), None, Some(variable)))
        };
        for (first, second) in [
            ("user", "password"),
            ("user", "token"),
            ("uri", "password"),
            ("uri", "user"),
        ] {
            let (Some(one), Some(other)) = (part(first), part(second)) else {
                continue;
            };
            let (given, beside) = if one.1.is_none() {
                (&other, &one)
            } else {
                (&one, &other)
            };
            let Some(source) = given.1 else {
                continue;
            };
            let same = beside.1.map_or_else(|| beside.2 == given.2, |other| other == source);
            if same {
                let word = match source {
                    Source::Secret(_) => "secret",
                    Source::Env(_) => "variable",
                    Source::File(_) => "file",
                    Source::Bash(_) => "bash line",
                    Source::Plain(_) => "undefined",
                };
                return self.refuse(&format!(
                    "{} and {} use the same {word}; each needs a source of its own",
                    one.0, other.0
                ));
            }
        }
        Ok(())
    }
}

impl Taken {
    /// Puts the references where the kind kept the placeholders, in the object that it gave; `route` is true for the route
    /// that `checkTunnel` gave, else a tunnel is what stands under the key `tunnel`. A target and its tunnel both have a
    /// passwordEnv, and two sources may share a placeholder, so each gets only its own.
    pub fn restore(&self, checked: &mut Object, route: bool) {
        if !self.written.is_empty() {
            self.walk(checked, &mut Vec::new(), route);
        }
    }

    fn walk(&self, object: &mut Object, path: &mut Vec<String>, route: bool) {
        for (key, item) in object.iter_mut() {
            path.push(key.clone());
            if let Value::Object(inner) = item {
                self.walk(inner, path, route);
            }
            let in_tunnel = route || path.first().is_some_and(|first| first == "tunnel");
            let found = item.as_str().and_then(|placed| {
                self.written.iter().find(|w| {
                    w.tunnel == in_tunnel && w.placeholder == placed && w.targets.iter().any(|t| path.ends_with(t))
                })
            });
            if let Some(found) = found {
                *item = found.reference.clone().into();
            }
            path.pop();
        }
    }

    /// The text of a refusal of the kind, with the keys of `credentials` in place of the fields that they filled.
    pub fn rename(&self, error: InventoryError) -> InventoryError {
        let keys = field_keys(&self.kind).unwrap_or_default();
        let head = format!("{}: ", self.place);
        // An entry that wrote nothing for a key that it needs is told the key of credentials, not the old field.
        if !self.touched {
            let found = keys.iter().find(|(_, field)| {
                !self.raw.contains_key(*field)
                    && error
                        .0
                        .starts_with(&format!("{head}{field}: must be the name of an environment variable"))
            });
            return match found {
                Some((key, _)) => InventoryError(format!("{head}credentials.{key} is needed: {{ from, key }}")),
                None => error,
            };
        }
        // The fields of the kind that a refusal may name though the entry did not give them, then those it filled.
        let renamed = keys
            .iter()
            .map(|(key, field)| ((*field).to_owned(), format!("credentials.{key}")));
        let mut names: Vec<(String, String)> = Vec::new();
        for (word, name) in renamed.chain(self.used.iter().cloned()) {
            match names.iter_mut().find(|(known, _)| *known == word) {
                Some(known) => known.1 = name,
                None => names.push((word, name)),
            }
        }
        if names.is_empty() {
            return error;
        }
        names.sort_by_key(|(word, _)| std::cmp::Reverse(word.len()));
        let named = replace_words(error.0.get(head.len()..).unwrap_or_default(), &names);
        // A key that was not given is needed, rather than a name that is not one.
        InventoryError(format!("{head}{}", needed(&named).unwrap_or(named)))
    }
}

// Each of `names` that stands alone in the text, replaced. `user` is a word of the texts too, so it names the field only
// where a text starts with it.
fn replace_words(text: &str, names: &[(String, String)]) -> String {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut before: Option<char> = None;
    while let Some(next) = rest.chars().next() {
        let alone = before.is_none_or(|c| !word(c) && c != '.');
        let found = names.iter().filter(|_| alone).find(|(name, _)| {
            let after = rest.strip_prefix(name.as_str());
            (name != "user" || before.is_none()) && after.is_some_and(|after| !after.starts_with(word))
        });
        if let Some((name, written)) = found {
            out.push_str(written);
            before = name.chars().last();
            rest = rest.get(name.len()..).unwrap_or_default();
        } else {
            out.push(next);
            before = Some(next);
            rest = rest.get(next.len_utf8()..).unwrap_or_default();
        }
    }
    out
}

// "credentials.KEY is needed", for a text that says that the key is no name of a variable.
fn needed(text: &str) -> Option<String> {
    let (key, rest) = text
        .strip_prefix("credentials.")?
        .split_once(": must be the name of an environment variable")?;
    let letters = !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphabetic());
    let one_line = !rest.contains(['\n', '\r', '\u{2028}', '\u{2029}']);
    (letters && one_line).then(|| format!("credentials.{key} is needed: {{ from, key }}"))
}

#[cfg(test)]
mod tests;
