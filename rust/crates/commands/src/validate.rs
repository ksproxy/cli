//! src/validate.js: `ksproxy validate`. Whether every value from a secret or a variable is provided and the inventory
//! file is well formed, without contacting anything, without running a program of the inventory and without reading a
//! file of a credential. It writes nothing, asks for no missing value, and no line holds a value, a path of a file
//! source or the line of a bash source.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use ksp_base::audit::log_options_for;
use ksp_base::credentials::{Reference, Source};
use ksp_base::refs::is_secret_ref;
use ksp_base::traits::{Kind, OwnerTerminal, Store};
use ksp_base::{Env, Object, js, time};
use ksp_inventory::inventory::Inventory;
use ksp_inventory::inventory_access::{Checker, check_access, check_named, refusal_text};
use ksp_inventory::portforward::FORWARD_KEY;
use ksp_secrets::secret_sources::{SecretSources, Sources};
use ksp_ssh::askpass::ssh_password_problem;
use ksp_start::owner_ports::OWNER_LABEL;
use ksp_start::signals::{ProcessSignals, Signal};
use ksp_start::targets::{NotLoaded, load_project, name_of};
use ksp_wire::log_format::{Format, LineOptions, LogPrinter, Named, PrinterOptions, parse_log_format};
use serde_json::Value;
use tokio::sync::{broadcast, watch};

use crate::cli::Host;

const FORMAT: &str = "{kind}  {name}  {status}  {command}";
// A line is never clipped: the reason can be long.
const NO_CLIP: u64 = (1 << 53) - 1;
// The keys of a validated target that name a credential, by the word of credentials that fills them.
const NAMED: [(&str, &str); 6] = [
    ("userEnv", "user"),
    ("uriEnv", "uri"),
    ("passwordEnv", "password"),
    ("apiKeyEnv", "apiKey"),
    ("tokenEnv", "token"),
    ("keyEnv", "apiKey"),
];
const AUTH: [(&str, &str); 6] = [
    ("basicUserEnv", "user"),
    ("bearerEnv", "token"),
    ("basicPasswordEnv", "password"),
    ("tokenEnv", "token"),
    ("apiKeyEnv", "apiKey"),
    ("headerEnv", "headers"),
];
// The keys that hold a whole file.
const PATHS: [&str; 3] = ["identityFile", "kubeconfig", "clientConfig"];

fn count(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// One credential of a target.
struct Item {
    label: String,
    what: What,
    /// The password of an ssh login, which takes one line.
    ssh: bool,
}

enum What {
    /// A plain user name of credentials.
    Plain,
    /// A file that the program reads itself.
    Path,
    /// The name of a variable, or a reference of credentials.
    Name(String),
}

impl Item {
    fn new(label: impl Into<String>, what: What) -> Item {
        Item {
            label: label.into(),
            what,
            ssh: false,
        }
    }

    // A whole file: the path of one that the program reads itself, or the reference of its source.
    fn file(label: impl Into<String>, value: &Value) -> Item {
        let what = match value.as_str() {
            Some(name) if is_secret_ref(value) => What::Name(name.to_owned()),
            _ => What::Path,
        };
        Item::new(label, what)
    }

    fn name(&self) -> Option<&str> {
        match &self.what {
            What::Name(name) => Some(name),
            _ => None,
        }
    }
}

fn text_of<'a>(object: &'a Object, key: &str) -> Option<&'a str> {
    object.get(key).and_then(Value::as_str)
}

// The password of an ssh login and the path of its key, of a tunnel or a route.
fn login_items(way: &Object, prefix: &str) -> Vec<Item> {
    let password = text_of(way, "passwordEnv").map(|name| Item {
        ssh: true,
        ..Item::new(format!("{prefix}password"), What::Name(name.to_owned()))
    });
    let identity = way
        .get("identityFile")
        .map(|file| Item::file(format!("{prefix}identityFile"), file));
    password.into_iter().chain(identity).collect()
}

// Every credential of a validated target, in the order of the lines.
fn items_of(kind: &str, target: &Object) -> Vec<Item> {
    let mut items = Vec::new();
    if text_of(target, "user").is_some() {
        items.push(Item::new("user", What::Plain));
    }
    for (key, label) in NAMED {
        if let Some(name) = text_of(target, key) {
            items.push(Item {
                ssh: kind == "ssh",
                ..Item::new(label, What::Name(name.to_owned()))
            });
        }
    }
    let auth = target.get("auth").and_then(Value::as_object);
    for (key, label) in AUTH {
        if let Some(name) = auth.and_then(|auth| text_of(auth, key)) {
            items.push(Item::new(label, What::Name(name.to_owned())));
        }
    }
    let headers = target.get("secretHeaders").and_then(Value::as_object);
    for (n, name) in headers.into_iter().flatten().map(|(_, name)| name).enumerate() {
        let what = What::Name(js::to_text(name));
        items.push(Item::new(format!("headers[#{}]", n + 1), what));
    }
    // The variables of env of a command target (each value a name) or of a local mcp server ({ fromEnv }).
    let env = target.get("env").and_then(Value::as_object);
    if matches!(kind, "command" | "mcp") {
        for (variable, value) in env.into_iter().flatten() {
            let name = if kind == "command" {
                Some(value)
            } else {
                value.get("fromEnv")
            };
            if let Some(name) = name {
                let what = What::Name(js::to_text(name));
                items.push(Item::new(format!("env.{variable}"), what));
            }
        }
    }
    for key in PATHS {
        if let Some(value) = target.get(key).filter(|value| value.is_string()) {
            items.push(Item::file(key, value));
        }
    }
    if let Some(tunnel) = target.get("tunnel").and_then(Value::as_object) {
        items.extend(login_items(tunnel, "tunnel."));
    }
    items
}

// Whether a bash that this user may run is in a folder of PATH.
fn has_bash(searched: &str) -> bool {
    searched.split(':').filter(|folder| !folder.is_empty()).any(|folder| {
        let file = js::path::join(&[folder, "bash"]);
        let Ok(name) = std::ffi::CString::new(file.clone()) else {
            return false;
        };
        // SAFETY: the name is a NUL-terminated string that lives until the call returns.
        #[allow(unsafe_code)]
        let runs = unsafe { libc::access(name.as_ptr(), libc::X_OK) } == 0;
        runs && Path::new(&file).is_file()
    })
}

// What one credential gave: the text of the line, and the value when it was read.
struct Checked {
    text: Result<String, String>,
    value: Option<String>,
}

impl Checked {
    fn said(text: String) -> Checked {
        Checked {
            text: Ok(text),
            value: None,
        }
    }

    fn failed(error: String) -> Checked {
        Checked {
            text: Err(error),
            value: None,
        }
    }
}

// What the check of the credentials of one project needs.
struct Context<'a> {
    sources: SecretSources,
    refs: &'a [(String, Reference)],
    commands: Option<&'a Object>,
    // The variables that the inventory names and that are set.
    held: Env,
    searched: &'a str,
}

impl Context<'_> {
    async fn check(&self, item: &Item, about: &str) -> Checked {
        let label = &item.label;
        let not_read = || Checked::said(format!("{label}: file, not checked (start and doctor read it)"));
        let name = match &item.what {
            What::Plain => return Checked::said(format!("{label}: plain")),
            What::Path => return not_read(),
            What::Name(name) => name,
        };
        let reference = self.refs.iter().find(|(known, _)| known == name).map(|(_, r)| r);
        match reference.map(|reference| &reference.source) {
            Some(Source::File(_)) => return not_read(),
            Some(Source::Bash(_)) => {
                return if has_bash(self.searched) {
                    Checked::said(format!("{label}: bash, not run (start and doctor run it)"))
                } else {
                    Checked::failed(format!("{label}: bash: not found on PATH"))
                };
            }
            _ => {}
        }
        // An old field: its variable comes before its command, as at start.
        if reference.is_none()
            && self.held.get(name).is_none_or(String::is_empty)
            && self.commands.is_some_and(|commands| commands.contains_key(name))
        {
            return Checked::said(format!("{label}: command {name}, not run (start and doctor run it)"));
        }
        let got = match reference {
            None => self.sources.lookup(name, about).await,
            Some(reference) => self.sources.read(&reference.source, about, reference.whole).await,
        };
        let got = match got {
            Ok(got) => got,
            Err(missing) => return Checked::failed(format!("{label}: {}", missing.error)),
        };
        let source_name = match reference.map(|reference| &reference.source) {
            None => name.as_str(),
            Some(Source::Secret(key) | Source::Env(key)) => key.as_str(),
            Some(_) => "",
        };
        // ssh takes one line: start refuses another value at the login.
        if item.ssh
            && let Some(problem) = ssh_password_problem(name, &got.value)
        {
            return Checked::failed(format!("{label}: {problem}"));
        }
        // What the value is, without the value: its source and name.
        let what = match got.from.as_str() {
            "env" => format!("env {source_name}, set"),
            "store" => format!("secret {source_name}, remembered"),
            _ => "plain".into(),
        };
        // kubectl is not run here: only an open reads what a kubeconfig holds.
        let later = if label == "kubeconfig" {
            "; its content is checked at start"
        } else {
            ""
        };
        Checked {
            text: Ok(format!("{label}: {what}{later}")),
            value: Some(got.value),
        }
    }
}

// The signals that stop the run, and why it stopped.
struct Stopping {
    signals: broadcast::Receiver<Signal>,
    stop: watch::Sender<bool>,
    reason: Option<&'static str>,
}

impl Stopping {
    fn fire(&mut self, why: &'static str) {
        self.reason.get_or_insert(why);
        self.stop.send_replace(true);
    }

    fn aborted(&mut self) -> bool {
        while let Ok(signal) = self.signals.try_recv() {
            match signal {
                Signal::Interrupt => self.fire("Ctrl-C"),
                Signal::Terminate => self.fire("terminated"),
                Signal::HangUp => self.fire("terminal closed"),
                Signal::Resize | Signal::Continue => {}
            }
        }
        *self.stop.borrow()
    }
}

struct Run<'a> {
    host: &'a Host,
    env: &'a Env,
    terminal: Arc<dyn OwnerTerminal>,
    printer: LogPrinter,
    stopping: Stopping,
    // False once the output is closed, such as a pipe to head.
    alive: bool,
    ok: usize,
    targets: usize,
    warnings: usize,
    failed: usize,
    several: bool,
}

impl Run<'_> {
    fn write(&mut self, text: &str) {
        if self.alive && self.host.io.stdout.write(&format!("{text}\n")).is_err() {
            self.alive = false;
            self.stopping.fire("output closed");
        }
    }

    fn line(&mut self, kind: Option<&str>, name: &str, status: &str, message: &str) {
        let event = match status {
            "FAIL" => {
                self.failed += 1;
                "doctor_fail"
            }
            "WARN" => {
                self.warnings += 1;
                "target_warn"
            }
            _ => "doctor_ok",
        };
        let mut entry = Object::new();
        entry.insert("ts".into(), time::iso_string(time::now_ms()).into());
        entry.insert("event".into(), event.into());
        if let Some(kind) = kind {
            entry.insert("kind".into(), kind.into());
        }
        entry.insert("message".into(), message.into());
        let stdout = &self.host.io.stdout;
        let look = log_options_for(stdout.is_tty(), stdout.columns(), self.env);
        let how = LineOptions {
            width: Some(NO_CLIP),
            color: look.color,
            name: Some(name),
            show_id: false,
        };
        if let Some(line) = self.printer.line(&entry, how) {
            self.write(&line);
        }
    }

    // One line for one entry: FAIL with what is wrong, else WARN with the old fields, else OK with the sources. `refuses`
    // gives what the kind would refuse in the values read, by the names that the target uses for them.
    async fn entry(
        &mut self,
        context: &Context<'_>,
        line: (Option<&str>, &str),
        items: &[Item],
        warnings: &[String],
        about: &str,
        refuses: Option<(&dyn Kind, &Object, bool)>,
    ) -> bool {
        let mut results = Vec::new();
        for item in items {
            if self.stopping.aborted() {
                return false;
            }
            results.push(context.check(item, about).await);
        }
        if self.stopping.aborted() {
            return false;
        }
        let mut errors: Vec<String> = results.iter().filter_map(|r| r.text.clone().err()).collect();
        // A kind judges its values only when it has all of them: one that only a program gives is not read here.
        let all_read = items
            .iter()
            .zip(&results)
            .all(|(item, result)| matches!(item.what, What::Plain | What::Path) || result.value.is_some());
        if errors.is_empty()
            && all_read
            && let Some((kind, target, tunnelled)) = refuses
        {
            let values: Env = items
                .iter()
                .zip(&results)
                .filter_map(|(item, result)| Some((item.name()?.to_owned(), result.value.clone()?)))
                .collect();
            if let Some(refused) = kind.value_problem(target, &values, tunnelled) {
                // The kind names the source; the line names the key too: that of the longest name of the text.
                let mut named: Vec<&Item> = items
                    .iter()
                    .filter(|item| item.name().is_some_and(|name| refused.contains(name)))
                    .collect();
                named.sort_by_key(|item| std::cmp::Reverse(item.name().map(js::len)));
                errors.push(match named.first() {
                    Some(item) => format!("{}: {refused}", item.label),
                    None => refused,
                });
            }
        }
        let (kind, name) = line;
        if !errors.is_empty() {
            self.line(kind, name, "FAIL", &errors.join("; "));
            return false;
        }
        if warnings.is_empty() {
            let texts: Vec<String> = results.into_iter().filter_map(|r| r.text.ok()).collect();
            let message = if texts.is_empty() {
                "no credentials".into()
            } else {
                texts.join("; ")
            };
            self.line(kind, name, "OK", &message);
        } else {
            self.line(kind, name, "WARN", &warnings.join("; "));
        }
        true
    }

    async fn check_project(&mut self, project: Option<&str>, inventory: &Inventory, store: &Arc<dyn Store>) {
        let kinds = self.host.kinds.clone();
        let prefix = if self.several {
            format!("{}/", name_of(project))
        } else {
            String::new()
        };
        let env = self.env;
        let held: Env = inventory
            .credential_variables(&kinds)
            .into_iter()
            .filter_map(|name| {
                let value = env.get(&name)?.clone();
                Some((name, value))
            })
            .collect();
        let mut sources = Sources::new(store.clone(), self.terminal.clone(), Env::new());
        sources.held = held.clone();
        sources.stop = Some(self.stopping.stop.subscribe());
        sources.refs = inventory.references().to_vec();
        let context = Context {
            sources: SecretSources::new(sources),
            refs: inventory.references(),
            commands: inventory.targets().get("secrets").and_then(Value::as_object),
            held,
            searched: env.get("PATH").map_or("", String::as_str),
        };
        let reviewers = inventory.targets().get("reviewers").and_then(Value::as_object);
        for (name, reviewer) in reviewers.into_iter().flatten() {
            let key = reviewer.get("keyEnv").and_then(Value::as_str);
            let items: Vec<Item> = key
                .into_iter()
                .map(|key| Item::new("apiKey", What::Name(key.to_owned())))
                .collect();
            self.entry(
                &context,
                (None, &format!("{prefix}reviewer {name}")),
                &items,
                inventory.old_field_warnings("reviewer", name),
                &format!("the reviewer {name}"),
                None,
            )
            .await;
        }
        for kind in inventory.kinds(&kinds).iter() {
            let key = kind.names().key;
            for target in targets_of(inventory, key) {
                let name = text_of(target, "name").unwrap_or_default();
                let route = inventory.route(key, name);
                let mut items = items_of(kind.base_key(), target);
                // The login of a port forward is checked at the forward.
                if let Some(route) = route.filter(|route| !route.contains_key("forward")) {
                    items.extend(login_items(route, "tunnel."));
                }
                self.targets += 1;
                let fine = self
                    .entry(
                        &context,
                        (Some(kind.names().label), &format!("{prefix}{name}")),
                        &items,
                        inventory.old_field_warnings(key, name),
                        name,
                        Some((kind, target, route.is_some())),
                    )
                    .await;
                self.ok += usize::from(fine);
            }
        }
        // The port forwards with a new server or a new cluster, which are no targets.
        for forward in inventory.forwards().iter().filter(|forward| forward.target.is_none()) {
            let cluster = forward
                .cluster
                .as_deref()
                .filter(|cluster| inventory.new_clusters().contains(cluster))
                .and_then(|cluster| inventory.forward_cluster(cluster));
            let mut items = inventory
                .route(FORWARD_KEY, &forward.name)
                .map_or_else(Vec::new, |route| login_items(route, ""));
            if let Some(cluster) = cluster {
                let kubeconfig = cluster.get("kubeconfig").unwrap_or(&Value::Null);
                items.push(Item::file("kubeconfig", kubeconfig));
                if let Some(tunnel) = cluster.get("tunnel").and_then(Value::as_object) {
                    items.extend(login_items(tunnel, "tunnel."));
                }
            }
            self.entry(
                &context,
                (Some(OWNER_LABEL), &format!("{prefix}{}", forward.name)),
                &items,
                inventory.old_field_warnings(FORWARD_KEY, &forward.name),
                &format!("portforward {}", forward.name),
                None,
            )
            .await;
        }
    }

    // The inventory of one project: its line, then the credentials when it loaded.
    async fn project(&mut self, name: Option<&str>, loaded: &Result<Inventory, String>, store: &Arc<dyn Store>) {
        let check = self.check_name(name);
        let inventory = match loaded {
            Ok(inventory) => inventory,
            Err(error) => return self.line(None, &check, "FAIL", error),
        };
        let named = check_named(&[inventory], &Checker::own());
        if named.refusal.is_some() {
            let text = refusal_text(&named.problems, "a file that the inventory names");
            return self.line(None, &check, "FAIL", &text);
        }
        let targets = inventory
            .kinds(&self.host.kinds)
            .iter()
            .map(|kind| targets_of(inventory, kind.names().key).count())
            .sum();
        let reviewers = inventory.targets().get("reviewers").and_then(Value::as_object);
        let reviewers = reviewers.map_or(0, Object::len);
        let mut said = format!("loaded, {}", count(targets, "target"));
        if reviewers > 0 {
            said = format!("{said}, {}", count(reviewers, "reviewer"));
        }
        self.line(None, &check, "OK", &said);
        self.check_project(name, inventory, store).await;
    }

    fn check_name(&self, project: Option<&str>) -> String {
        if self.several {
            format!("{} inventory", name_of(project))
        } else {
            "inventory".into()
        }
    }
}

fn targets_of<'a>(inventory: &'a Inventory, key: &str) -> impl Iterator<Item = &'a Object> {
    let targets = inventory.targets().get(key).and_then(Value::as_array);
    targets.into_iter().flatten().filter_map(Value::as_object)
}

// The names of every line, for the width of the name column.
fn names_of(run: &Run<'_>, projects: &[Option<String>], loaded: &[Result<Inventory, String>]) -> Vec<String> {
    let mut names = Vec::new();
    for (project, loaded) in projects.iter().zip(loaded) {
        names.push(run.check_name(project.as_deref()));
        let Ok(inventory) = loaded else {
            continue;
        };
        let prefix = if run.several {
            format!("{}/", name_of(project.as_deref()))
        } else {
            String::new()
        };
        let reviewers = inventory.targets().get("reviewers").and_then(Value::as_object);
        names.extend(
            reviewers
                .into_iter()
                .flatten()
                .map(|(name, _)| format!("{prefix}reviewer {name}")),
        );
        for kind in inventory.kinds(&run.host.kinds).iter() {
            let targets = targets_of(inventory, kind.names().key);
            names.extend(targets.map(|target| format!("{prefix}{}", text_of(target, "name").unwrap_or_default())));
        }
        let forwards = inventory.forwards().iter().filter(|forward| forward.target.is_none());
        names.extend(forwards.map(|forward| format!("{prefix}{}", forward.name)));
    }
    names
}

/// Runs `ksproxy validate` for the projects, several of them when `every_project` or more than one; `env` is the root
/// environment, without a project. 0 when every line is OK or WARN, else 1.
pub(crate) async fn validate(
    host: &Host,
    projects: &[Option<String>],
    every_project: bool,
    env: &Env,
) -> Result<i32, String> {
    let signals = match &host.signals {
        Some(signals) => signals.clone(),
        None => ProcessSignals::listen().map_err(|error| error.to_string())?,
    };
    let (stop, _) = watch::channel(false);
    let stopping = Stopping {
        signals: signals.subscribe(),
        stop,
        reason: None,
    };
    let terminal = host.terminal_or_own(signals.interrupt());
    let several = every_project || projects.len() > 1;
    let Format::Pattern(format) = parse_log_format(FORMAT)? else {
        return Err("the format of validate has no field".into());
    };
    let printer = LogPrinter::new(
        &host.kinds,
        PrinterOptions {
            format: Format::Pattern(format),
            project: None,
            several,
            verbose: false,
            max_name: usize::MAX,
            rule_text: None,
        },
    );
    let mut run = Run {
        host,
        env,
        terminal: terminal.clone(),
        printer,
        stopping,
        alive: true,
        ok: 0,
        targets: 0,
        warnings: 0,
        failed: 0,
        several,
    };
    let first = if several { "xxxxxxxx inventory" } else { "inventory" };
    run.printer.set_names([Named::Whole(first)]);
    let asked: Vec<Option<&str>> = projects.iter().map(Option::as_deref).collect();
    let access = check_access(&asked, env, &Checker::own())?;
    if access.refusal.is_some() {
        run.line(
            None,
            "inventory",
            "FAIL",
            &refusal_text(&access.problems, "the inventory"),
        );
    } else {
        let mut loaded = Vec::new();
        for project in &asked {
            loaded.push(match load_project(&host.kinds, *project, env) {
                Ok(inventory) => Ok(inventory),
                Err(NotLoaded::Inventory(error)) => Err(error),
                Err(NotLoaded::Other(error)) => return Err(error),
            });
        }
        let names = names_of(&run, projects, &loaded);
        run.printer.set_names(names.iter().map(|name| Named::Whole(name)));
        // The store, and the keychain program it may run, get no credential variable of any valid inventory file.
        let mut credentials: BTreeSet<String> = loaded
            .iter()
            .filter_map(|one| one.as_ref().ok())
            .flat_map(|inventory| inventory.credential_variables(&host.kinds))
            .collect();
        let store: Arc<dyn Store> = match &host.read_store {
            Some(store) => store.clone(),
            None => {
                credentials.extend(host.every_credential(env)?);
                let names: Vec<String> = credentials.into_iter().collect();
                Arc::new(host.vault_without(env, &names, terminal)?)
            }
        };
        for (project, loaded) in asked.iter().zip(&loaded) {
            if run.stopping.aborted() {
                break;
            }
            run.project(*project, loaded, &store).await;
        }
    }
    run.stopping.aborted();
    if let Some(reason) = run.stopping.reason {
        run.line(None, "validate", "FAIL", &format!("stopped: {reason}"));
    }
    let summary = format!(
        "{} of {} targets OK, {}",
        run.ok,
        run.targets,
        count(run.warnings, "warning")
    );
    run.write(&summary);
    Ok(i32::from(run.failed > 0))
}
