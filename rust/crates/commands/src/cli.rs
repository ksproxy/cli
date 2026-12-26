//! src/cli.js: the command line.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use ksp_agent::agent_md::{ADD_AGENTS, agent_command, mcp_config};
use ksp_agent::mcp::SERVER_VERSION;
use ksp_agent::stdio::Signals;
use ksp_base::http::{Fetch, NodeFetch};
use ksp_base::traits::{Kinds, OwnerTerminal, Store, cli_name};
use ksp_base::{Env, js, paths, text};
use ksp_inventory::inventory_access::{Checker, check_access};
use ksp_inventory::portforward::FORWARD_KEY;
use ksp_inventory::projects::{every_credential, other_inventories};
use ksp_mcpkind::login::LoginLimits;
use ksp_secrets::vault_access::VaultAccess;
use ksp_start::input::{Input, Interrupt};
use ksp_start::io::Io;
use ksp_start::signals::ProcessSignals;
use ksp_start::targets::without_variables;
use ksp_wire::log_format::RuleFinder;

use crate::DoctorLimits;
use crate::doctor::doctor;
use crate::expose_cli::{Choice, NEEDS_LISTEN, NEEDS_WHAT, expose, list_and_flag, parse_expose_args};
use crate::outer::{INTERRUPTED, interrupted};
use crate::portforward_cli::{parse_portforward_args, portforward};
use crate::secrets_cli::{SecretStore, name_of_set, secrets_command};
use crate::validate::validate;
use ksp_agent::expose::parse_expose;
use ksp_base::projects::project_names;
use ksp_base::trust::CaFile;
use ksp_screen::install_icons::install_icons;
use ksp_screen::{Screen, ScreenOptions};
use ksp_ssh::route_master_stderr;
use ksp_start::many::{Plan, start_many};
use ksp_start::reconnect_cli::{Reconnect, reconnect_command};
use ksp_start::screen_host::ScreenHost as _;
use ksp_start::start::{Host as StartHost, StartOptions, start};
use ksp_start::targets::Named;
use tokio::io::{AsyncRead, AsyncWrite};

pub mod args;
mod check;
mod files;
mod serve;
mod show;

use args::{ALL_PROJECTS, NotTaken, Take, Taken, take_project};

const START_INDENT: &str = "        ";
const USAGE_WIDTH: usize = 78;
const PROJECT_USAGE: &str = "[--project NAME]";
// The last item of the start lines: the extra CA files, which doctor takes as start ... too.
const EXTRA_CA_USAGE: &str = "[--extra-ca-file FILE]...";
/// `WEB_NEEDS_TERMINAL`.
pub const INTERACTIVE_NEEDS_TERMINAL: &str = "--interactive needs a terminal";
const WEB_NEEDS_TERMINAL: &str = "--view needs a terminal";
const NO_INVENTORY: &str = "no inventory \u{2014} run: ksproxy init";

/// The input and output of `ksproxy mcp`, and the signals that stop it.
pub struct Stdio {
    pub input: Box<dyn AsyncRead + Send + Unpin>,
    pub output: Box<dyn AsyncWrite + Send + Unpin>,
    pub signals: Signals,
}

/// What the command line gets from around it (`host` of the JavaScript).
pub struct Host {
    pub kinds: Arc<Kinds>,
    pub io: Io,
    /// `process.execPath`: the program, as `mcp-template` names it.
    pub exec_path: String,
    /// `ruleLookup` of the rules history, which `log` shows a rule with.
    pub rule_lookup: fn(Arc<Kinds>, &Env) -> RuleFinder,
    /// The terminal of the owner; None: standard input and error of the process.
    pub terminal: Option<Arc<dyn OwnerTerminal>>,
    /// The store of `secrets`; None: the store of this machine.
    pub vault: Option<Arc<dyn SecretStore>>,
    /// The store that `validate` reads; None: the store of this machine.
    pub read_store: Option<Arc<dyn Store>>,
    /// The signals of the process; None: it listens itself.
    pub signals: Option<ProcessSignals>,
    /// The times of `doctor`.
    pub doctor_limits: DoctorLimits,
    /// The picker of `portforward`; None: that of the terminal of this process.
    pub picker: Option<Arc<dyn ksp_start::targets::Picker>>,
    /// Whether standard input is a terminal, for `portforward`; None: what standard input of this process is.
    pub input_tty: Option<bool>,
    /// What `expose` reads typed lines from; None: standard input of this process.
    pub input: Option<ksp_start::input::Input>,
    /// The clock of `expose`; None: that of the machine.
    pub now: Option<ksp_wire::listener_lines::Now>,
    /// How often `expose` looks whether its token expires soon.
    pub warn_every: std::time::Duration,
    /// `fetch`, with which `secrets forget` tells the server of a login that it is over.
    pub fetch: Arc<dyn Fetch>,
    /// How long `secrets forget` waits for the lock of a login, and how old a lock is taken over.
    pub lock_limits: LoginLimits,
    /// For `mcp`; None: standard input and output of the process, and its signals.
    pub stdio: Mutex<Option<Stdio>>,
}

impl Host {
    pub fn new(kinds: Arc<Kinds>, io: Io) -> Host {
        // As `process.execPath`, the real path of the program.
        let program = std::env::current_exe()
            .and_then(|program| program.canonicalize())
            .map_or_else(|_| "ksproxy".into(), |program| program.to_string_lossy().into_owned());
        Host {
            kinds,
            io,
            exec_path: program,
            rule_lookup: ksp_web::rules_history::rule_lookup,
            terminal: None,
            vault: None,
            read_store: None,
            signals: None,
            doctor_limits: DoctorLimits::default(),
            picker: None,
            input_tty: None,
            input: None,
            now: None,
            warn_every: ksp_wire::listener_lines::WARN_EVERY,
            fetch: Arc::new(NodeFetch),
            lock_limits: LoginLimits::default(),
            stdio: Mutex::new(None),
        }
    }

    // The terminal of the owner; `interrupt` is what a Ctrl-C at a question does.
    pub(crate) fn terminal_or_own(&self, interrupt: Interrupt) -> Arc<dyn OwnerTerminal> {
        let own = || Input::own().terminal(&self.io, interrupt);
        self.terminal.clone().unwrap_or_else(own)
    }

    // The credential variables that every valid inventory file names.
    pub(crate) fn every_credential(&self, env: &Env) -> Result<Vec<String>, String> {
        every_credential(env, &other_inventories(env)?, &self.kinds)
    }

    // The store of this machine, without the variables of `names`: its keychain program gets none of them.
    pub(crate) fn vault_without(
        &self,
        env: &Env,
        names: &[String],
        terminal: Arc<dyn OwnerTerminal>,
    ) -> Result<VaultAccess, String> {
        VaultAccess::new(without_variables(env, names), terminal)
    }

    // A line on standard output. A stream that is gone takes nothing, and nothing is said about it.
    pub(crate) fn out(&self, text: &str) {
        self.io.stdout.write(&format!("{text}\n")).ok();
    }

    pub(crate) fn err(&self, text: &str) {
        self.io.stderr.write(&format!("{text}\n")).ok();
    }

    // The message and the usage, on standard error: exit code 2.
    pub(crate) fn usage_error(&self, message: &str) -> i32 {
        self.err(message);
        self.io.stderr.write(&usage(&self.kinds)).ok();
        2
    }
}

// The start line of the usage, from the list of kinds: the flag of each kind that is not brokered, then --all and
// --verbose, then the flags of the brokered kinds and --portforward, --project and --extra-ca-file on lines of their
// own, wrapped at USAGE_WIDTH. A kind without a flag shows none.
fn start_usage(kinds: &Kinds) -> String {
    let shown: Vec<(bool, String)> = kinds
        .flagged()
        .enumerate()
        .filter_map(|(at, kind)| {
            let letters = if at % 2 == 0 { "a,b" } else { "x,y" };
            let flag = kind.names().flag?;
            Some((kind.brokered(), format!("[--{flag} {letters}]")))
        })
        .collect();
    let mut first: Vec<&str> = shown
        .iter()
        .filter(|(brokered, _)| !brokered)
        .map(|(_, text)| text.as_str())
        .collect();
    first.extend(["[--all]", "[-v|--verbose]", "[--view]"]);
    let mut lines = vec![format!("  start {}", first.join(" "))];
    let forward = format!("[--{FORWARD_KEY} a,b]");
    let brokered = shown
        .iter()
        .filter(|(brokered, _)| *brokered)
        .map(|(_, text)| text.as_str());
    let rest =
        std::iter::once("[-i|--interactive]")
            .chain(brokered)
            .chain([forward.as_str(), PROJECT_USAGE, EXTRA_CA_USAGE]);
    let mut line = String::new();
    for text in rest {
        if !line.is_empty() && START_INDENT.len() + line.len() + 1 + text.len() > USAGE_WIDTH {
            lines.push(format!("{START_INDENT}{line}"));
            line.clear();
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(text);
    }
    if !line.is_empty() {
        lines.push(format!("{START_INDENT}{line}"));
    }
    lines.join("\n")
}

// The kind names check takes, from the list of kinds.
fn check_kinds(kinds: &Kinds) -> String {
    let names: Vec<&str> = kinds.iter().map(cli_name).collect();
    format!("<{}>", names.join("|"))
}

/// `usage()`.
pub fn usage(kinds: &Kinds) -> String {
    let start = start_usage(kinds);
    let checked = check_kinds(kinds);
    let indent = " ".repeat(44);
    let at = |name: &str, what: &str| format!("{name:<44}{what}");
    let lines = [
        "Usage: ksproxy <command>".to_owned(),
        String::new(),
        "Commands:".to_owned(),
        format!("  init {PROJECT_USAGE}                     write a sample inventory (never overwrites)"),
        start,
        format!("{indent}pick targets, open them, stay in the foreground"),
        at("  start ... --project a,b", "run several projects in one start"),
        at(&format!("  start ... {ALL_PROJECTS}"), "run every project in one start"),
        at(
            "  start ... --log-format FORMAT",
            "the log lines as a pattern of fields, such as '{time} {status} {name} {command}', or json",
        ),
        at(
            "  doctor ... [NAME...]",
            "check each target start ... would open, then close it",
        ),
        format!("  validate [--project NAME | {ALL_PROJECTS}]"),
        format!("{indent}check the inventory, secrets and variables; connect and run nothing"),
        format!("  portforward [--project a,b | {ALL_PROJECTS}] [--all | NAME...]"),
        format!("{indent}open your own ports, without targets; stay in the foreground"),
        // --ssh a,b stands for the flag of every kind that start has one for.
        "  expose (--all | --ssh a,b ... | ENTRY[,ENTRY...]) --listen HOST:PORT".to_owned(),
        format!("{START_INDENT}[--project a,b | {ALL_PROJECTS}] [--new-token]"),
        format!("{START_INDENT}[--tls-cert FILE --tls-key FILE]"),
        format!("{indent}serve targets of the running starts over HTTP on the local network"),
        format!("  status {PROJECT_USAGE}                   show every live session and each target's state"),
        format!("  list {PROJECT_USAGE} [KIND]              list every target the inventory files define, by project and kind"),
        at(
            "  reconnect [--project NAME] TARGET",
            "connect one target of the running start again",
        ),
        format!("  log [-n N] [--denied] [--json] [--from ADDRESS] {PROJECT_USAGE}"),
        format!("{indent}show the last N log entries (default 50)"),
        at(
            "  log ... --log-format FORMAT",
            "the lines as a pattern of fields, such as '{time} {status} {name} {command}', or json (as --json)",
        ),
        format!("  check {PROJECT_USAGE}\n{START_INDENT}{checked}\n{START_INDENT}<name> <command...>"),
        format!("{indent}say whether a command would be allowed"),
        format!("  mcp [--project NAME | {ALL_PROJECTS}]     run the MCP server on stdio (started by the agent)"),
        format!("  mcp-template <claude|codex|gemini|cline|json> [--project NAME | {ALL_PROJECTS}]"),
        format!("{indent}print the command or the JSON that adds ksproxy to your agent"),
        "  token                                     show when the network token was made, expires and was last used".to_owned(),
        "  token revoke                              revoke the network token at once".to_owned(),
        "  secrets                                   list the names that the store remembers, with a hint or size of each".to_owned(),
        "  secrets set NAME [VALUE]                  remember VALUE for NAME, or type it, hidden".to_owned(),
        "  secrets set NAME --from-file PATH         remember the content of the file PATH for NAME".to_owned(),
        "  secrets forget NAME                       forget the remembered value of NAME".to_owned(),
        String::new(),
        "Options:".to_owned(),
        "  -h, --help                                show this help".to_owned(),
        "  --version                                 show the version".to_owned(),
        "  --project NAME                            use the project NAME (projects/NAME.json), or default (inventory.json)".to_owned(),
    ];
    lines.join("\n") + "\n"
}

// The flags with which expose serves every target of the projects that start or doctor serve.
fn expose_all_flags(taken: &Taken) -> String {
    if taken.all_projects {
        return format!("{ALL_PROJECTS} --all");
    }
    if taken.projects == [None] {
        return "--all".into();
    }
    let names: Vec<&str> = taken
        .projects
        .iter()
        .map(|project| project.as_deref().unwrap_or(paths::PROJECT_DEFAULT))
        .collect();
    format!("--project {} --all", names.join(","))
}

// Why start or doctor does not take the options of the listener in `given`, and what to run for them. It names the
// first, and the line to run has every one, so that who copies it does not go from https to http.
fn moved_text(command: &str, given: &[String], taken: &Taken) -> String {
    let has = |flag: &str| given.iter().any(|one| one == flag);
    let tls = if has("--tls-cert") || has("--tls-key") {
        " --tls-cert FILE --tls-key FILE"
    } else {
        ""
    };
    let token = if has("--new-token") { " --new-token" } else { "" };
    let beside = if command == "start" { "it" } else { "ksproxy start" };
    format!(
        "{command} has no {} any more: run \"ksproxy expose {} --listen HOST:PORT{tls}{token}\" beside {beside}",
        given.first().map_or("", String::as_str),
        expose_all_flags(taken),
    )
}

// The projects of start and doctor: those that were named, or with --all-projects the default when inventory.json
// exists and then every project file by name, read now, once. The error is the exit code, once it was said why there
// are none.
fn projects_of(host: &Host, taken: &Taken, env: &Env) -> Result<Result<Vec<Option<String>>, i32>, String> {
    if !taken.all_projects {
        return Ok(Ok(taken.projects.clone()));
    }
    let (names, problem) = ksp_base::projects::project_names(env);
    if problem.is_some() || names.is_empty() {
        host.err(problem.as_deref().unwrap_or(NO_INVENTORY));
        return Ok(Err(1));
    }
    if names.contains(&None)
        && let Some(old) = args::old_default_refusal(env)?
    {
        return Ok(Err(host.usage_error(&old)));
    }
    Ok(Ok(names))
}

// Whether the inventory files may not be used because others can change them: the refusal is said as start says it,
// and the command that asked ends with 1 before it runs anything.
fn unsafe_inventories(host: &Host, env: &Env) -> Result<bool, String> {
    let (names, _) = ksp_base::projects::project_names(env);
    let names: Vec<Option<&str>> = names.iter().map(Option::as_deref).collect();
    let access = check_access(&names, env, &Checker::own())?;
    for line in access.refusal.iter().flatten() {
        host.err(line);
    }
    Ok(access.refusal.is_some())
}

// The arguments of start and doctor, or the exit code once it was said why they are not taken.
fn start_args(host: &Host, command: &str, taken: &Taken) -> Result<args::StartArgs, i32> {
    let several = taken.all_projects || taken.projects.len() > 1;
    match args::parse_start_args(&taken.rest, &host.kinds, several, command == "doctor") {
        Ok(parsed) => Ok(parsed),
        Err(NotTaken::Moved(given)) => {
            host.err(&moved_text(command, &given, taken));
            Err(1)
        }
        Err(NotTaken::Error(message)) => Err(host.usage_error(&message)),
    }
}

// `ksproxy secrets`. The store, and the keychain program it runs, get no credential variable of any valid inventory
// file, and not the variable that set names, when that is a secret name: it may be exported though no inventory names
// it yet.
async fn secrets(host: &Host, args: &[String], env: &Env) -> Result<i32, String> {
    if unsafe_inventories(host, env)? {
        return Ok(1);
    }
    // A Ctrl-C at a question cancels it, and no more, as a SIGINT that nothing listens to does in Node.
    let terminal = host.terminal_or_own(Arc::new(|| {}));
    let vault: Arc<dyn SecretStore> = match &host.vault {
        Some(vault) => vault.clone(),
        None => {
            let mut names = host.every_credential(env)?;
            names.extend(name_of_set(args));
            Arc::new(host.vault_without(env, &names, terminal.clone())?)
        }
    };
    // A SIGINT from outside ends it, at a question too, which is given back.
    let interrupted = interrupted(host.signals.as_ref())?;
    tokio::select! {
        biased;
        code = secrets_command(args, host, terminal, vault) => Ok(code),
        () = interrupted => Ok(INTERRUPTED),
    }
}

// `ksproxy expose`: the words are read, then what it needs is asked for, before any inventory is. --project and
// --all-projects are read as for start. What it serves is a list, or the flags of start for the projects they name.
async fn expose_words(host: &Host, words: &[String], env: &Env) -> Result<i32, String> {
    let take = Take {
        list: true,
        env: Some(env),
        all_projects: true,
        ..Take::default()
    };
    let taken = match take_project(words, take) {
        Ok(taken) => taken,
        Err(message) => return Ok(host.usage_error(&message)),
    };
    let several = taken.all_projects || taken.projects.len() > 1;
    let plan = match parse_expose_args(&taken.rest, &host.kinds, several) {
        Ok(plan) => plan,
        Err(message) => return Ok(host.usage_error(&message)),
    };
    for (missing, text) in [
        (plan.listen.is_empty(), NEEDS_LISTEN),
        (!plan.all && plan.named.is_empty() && plan.words.is_empty(), NEEDS_WHAT),
    ] {
        if missing {
            host.err(text);
            return Ok(1);
        }
    }
    let beside = words
        .iter()
        .map(|word| word.split('=').next().unwrap_or_default())
        .find(|flag| {
            matches!(*flag, "--all" | ALL_PROJECTS | "--project")
                || flag
                    .strip_prefix("--")
                    .is_some_and(|flag| host.kinds.by_flag(flag).is_some())
        });
    if !plan.words.is_empty()
        && let Some(flag) = beside
    {
        return Ok(host.usage_error(&list_and_flag(flag)));
    }
    let choice = if !plan.words.is_empty() {
        match parse_expose(&host.kinds, &plan.words) {
            Ok(entries) => Choice::List(entries),
            Err(message) => return Ok(host.usage_error(&text::sanitize_for_terminal(&message))),
        }
    } else if taken.all_projects {
        Choice::Every
    } else {
        Choice::Flags(taken.projects.clone())
    };
    // As for start, a line that does not say default is not refused for an old project of that name: the flags then mean
    // inventory.json, and take_project has refused --project default. A list that names default is refused, and
    // --all-projects when it serves the default.
    let has_default = match &choice {
        Choice::Every => project_names(env).0.contains(&None),
        Choice::List(entries) => entries.iter().any(|entry| entry.project.is_none()),
        Choice::Flags(_) => false,
    };
    if has_default && let Some(old) = args::old_default_refusal(env)? {
        return Ok(host.usage_error(&old));
    }
    expose(host, choice, plan, env).await
}

// The full screen of --interactive for as long as this lives: then the lines of ssh go to standard error again, and the
// terminal is given back.
struct Shown(Arc<Screen>);

impl Shown {
    fn new(screen: Screen) -> Shown {
        let screen = Arc::new(screen);
        let said = screen.clone();
        route_master_stderr(Some(Arc::new(move |line: &str| said.say(line))));
        Shown(screen)
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        route_master_stderr(None);
        self.0.close();
    }
}

// One project runs through `start`; anything more, and --all-projects always, through `start_many`.
async fn start_command(host: &Host, taken: &Taken, env: &Env) -> Result<i32, String> {
    let parsed = match start_args(host, "start", taken) {
        Ok(parsed) => parsed,
        Err(code) => return Ok(code),
    };
    // The address of the page would stand in a file or in a service's log: --view wants a terminal on standard error.
    if parsed.web && !host.io.stderr.is_tty() {
        host.err(WEB_NEEDS_TERMINAL);
        return Ok(1);
    }
    let input = host.input.clone().unwrap_or_else(Input::own);
    // The screen of --interactive needs a terminal on standard input and error: it is the one place that shows the rows.
    if parsed.interactive {
        let stdin = host.input_tty.unwrap_or_else(|| input.is_tty());
        if !stdin || !host.io.stderr.is_tty() || env.get("TERM").is_some_and(|term| term == "dumb") {
            return Ok(host.usage_error(INTERACTIVE_NEEDS_TERMINAL));
        }
    }
    let projects = if taken.projects.len() == 1 {
        taken.projects.clone()
    } else {
        match projects_of(host, taken, env)? {
            Ok(projects) => projects,
            Err(code) => return Ok(code),
        }
    };
    let signals = match &host.signals {
        Some(signals) => signals.clone(),
        None => ProcessSignals::listen().map_err(|error| error.to_string())?,
    };
    let several = taken.all_projects || taken.projects.len() > 1;
    let screen = parsed.interactive.then(|| {
        let label = if several {
            "all projects".to_owned()
        } else {
            taken.project().unwrap_or(paths::PROJECT_DEFAULT).to_owned()
        };
        Shown::new(Screen::new(ScreenOptions {
            io: host.io.clone(),
            env: env.clone(),
            input: input.clone(),
            signals: signals.clone(),
            label,
            several,
            serves: expose_all_flags(taken),
            verbose: parsed.verbose,
            kinds: host.kinds.clone(),
        }))
    });
    // Only a start that goes on to show the screen installs the font: one that ends before writes nothing.
    if let Some(Shown(screen)) = &screen {
        let (stderr, env) = (host.io.stderr.clone(), env.clone());
        screen.before_open(Box::new(move || {
            let platform = if cfg!(target_os = "macos") {
                "darwin"
            } else {
                std::env::consts::OS
            };
            if let Some(font) = install_icons(&env, platform) {
                let font = text::sanitize_for_terminal(&font);
                stderr
                    .write(&format!("installed the font for the icons: {font}\n"))
                    .ok();
            }
        }));
    }
    let mut made = StartHost::new(host.kinds.clone(), host.io.clone(), input, signals);
    made.terminal = host.terminal.clone();
    if let Some(Shown(screen)) = &screen {
        made.rows = Some(screen.rows());
        made.terminal = Some(screen.terminal());
        made.screen = Some(screen.clone());
    }
    let options = StartOptions {
        all: parsed.all,
        verbose: parsed.verbose,
        web: parsed.web,
        named: named_of(&host.kinds, &parsed.named),
        log_format: parsed.log_format,
    };
    // One project runs exactly as before, with the files of --extra-ca-file.
    made.extra_ca_files = parsed
        .extra_ca_files
        .into_iter()
        .map(|(written, path)| CaFile { written, path })
        .collect();
    if let [project] = &taken.projects[..] {
        return start(options, paths::with_project(env, project.as_deref()), made).await;
    }
    let plan = Plan {
        projects,
        every_project: taken.all_projects,
        options,
    };
    start_many(plan, paths::with_project(env, None), made).await
}

/// The names that the flags gave, by the key of each kind, and those of the ports of the owner.
pub(crate) fn named_of(kinds: &Kinds, flags: &BTreeMap<String, Vec<String>>) -> Named {
    Named {
        kinds: flags
            .iter()
            .filter_map(|(flag, names)| Some((kinds.by_flag(flag)?.names().key.to_owned(), names.clone())))
            .collect(),
        ports: flags.get(FORWARD_KEY).cloned(),
    }
}

/// `main`: the exit code, or the text of the error that the command line ends with.
pub async fn main(argv: &[String], env: Env, host: &Host) -> Result<i32, String> {
    let (command, words) = match argv.split_first() {
        Some((command, words)) if command != "--help" && command != "-h" => (command.as_str(), words),
        _ => {
            host.io.stdout.write(&usage(&host.kinds)).ok();
            return Ok(0);
        }
    };
    let root = || paths::with_project(&env, None);
    match command {
        "--version" => {
            host.out(SERVER_VERSION);
            return Ok(0);
        }
        "token" => return files::token(host, words, &root()),
        "expose" => return expose_words(host, words, &root()).await,
        "secrets" => return secrets(host, words, &root()).await,
        _ => {}
    }
    let start_like = matches!(command, "start" | "doctor" | "portforward");
    let take = Take {
        before_kind: command == "check",
        list: start_like,
        env: Some(&env),
        named: matches!(command, "list" | "reconnect"),
        all_projects: start_like || matches!(command, "validate" | "mcp" | "mcp-template"),
    };
    let taken = match take_project(words, take) {
        Ok(taken) => taken,
        Err(message) => return Ok(host.usage_error(&message)),
    };
    let project_env = paths::with_project(&env, taken.project());
    match command {
        "init" => files::init(host, &project_env),
        "start" => start_command(host, &taken, &env).await,
        "doctor" => {
            let parsed = match start_args(host, command, &taken) {
                Ok(parsed) => parsed,
                Err(code) => return Ok(code),
            };
            let projects = match projects_of(host, &taken, &env)? {
                Ok(projects) => projects,
                Err(code) => return Ok(code),
            };
            doctor(host, &projects, taken.all_projects, &parsed, &root()).await
        }
        "validate" => {
            if let Some(word) = taken.rest.first() {
                let word = text::sanitize_for_terminal(word);
                return Ok(host.usage_error(&format!("unknown option for validate: {word}")));
            }
            // validate takes no list: the one project that was taken, unless it is all of them.
            let one = Taken {
                projects: vec![taken.project().map(str::to_owned)],
                ..taken.clone()
            };
            let projects = match projects_of(host, &one, &env)? {
                Ok(projects) => projects,
                Err(code) => return Ok(code),
            };
            validate(host, &projects, taken.all_projects, &root()).await
        }
        "portforward" => {
            let count = if taken.all_projects {
                usize::MAX
            } else {
                taken.projects.len()
            };
            let parsed = match parse_portforward_args(&taken.rest, &host.kinds, count) {
                Ok(parsed) => parsed,
                Err(message) => return Ok(host.usage_error(&message)),
            };
            let projects = match projects_of(host, &taken, &env)? {
                Ok(projects) => projects,
                Err(code) => return Ok(code),
            };
            portforward(host, &projects, taken.all_projects, &parsed, &root()).await
        }
        "status" => show::status(host, &project_env).await,
        "list" => show::list(host, &taken, &root()),
        "reconnect" => {
            if unsafe_inventories(host, &root())? {
                return Ok(1);
            }
            let env = root();
            let asked = Reconnect {
                project: taken.project(),
                named: taken.named,
                rest: &taken.rest,
            };
            match reconnect_command(&host.kinds, asked, &env, &host.io).await {
                Ok(code) => Ok(code),
                Err(message) => Ok(host.usage_error(&message)),
            }
        }
        "log" => match args::parse_log_args(&taken.rest) {
            Ok(parsed) => show::log(host, parsed, &project_env),
            Err(message) => Ok(host.usage_error(&message)),
        },
        "check" => check::check(host, &taken.rest, &project_env),
        "mcp" => serve::mcp(host, &taken, project_env).await,
        "mcp-template" => {
            let mut words = taken.rest.iter().map(String::as_str);
            let agent = words.next();
            let known = |name: &str| name == "json" || ADD_AGENTS.contains(&name);
            let wrong = match (agent, words.next()) {
                (Some(agent), None) if known(agent) => None,
                (Some(agent), Some(more)) if known(agent) => {
                    Some(format!("unexpected word: {}", text::sanitize_for_terminal(more)))
                }
                (Some(agent), _) => Some(format!("unknown agent: {}", text::sanitize_for_terminal(agent))),
                (None, _) => Some("no agent given".into()),
            };
            if let Some(wrong) = wrong {
                let names = ADD_AGENTS.join(", ");
                return Ok(host.usage_error(&format!("{wrong}: use {names} or json")));
            }
            let (project, every) = (taken.project(), taken.all_projects);
            host.out(&match agent {
                Some("json") | None => js::stringify_pretty(&mcp_config(&host.exec_path, None, project, every)),
                Some(agent) => agent_command(agent, &host.exec_path, None, project, every),
            });
            Ok(0)
        }
        _ => Ok(host.usage_error(&format!("unknown command: {command}"))),
    }
}
