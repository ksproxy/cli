//! src/all-projects.js: what answers for every running project. A target is named `PROJECT/TARGET`; a call runs with
//! the short name and the environment of its project, and the full name is put in on the way out.

use crate::mcp::{Backend, How, LoadInventory, inventory_for_tools, listed_kinds, may_have_mcp};
use crate::session_tools::{SessionStamp, SessionTool, file_stamp};
use crate::tools::{self, CallContext, KeyFile, Stderr, View};
use ksp_base::broker::Answer;
use ksp_base::checks::is_target_name;
use ksp_base::mcp_names::MAX_NAME;
use ksp_base::paths::{self, PROJECT_DEFAULT, with_project};
use ksp_base::projects::{self, is_project_folder, live_sessions, project_file_names, project_folders, project_names};
use ksp_base::traits::{Boxed, Kind, Kinds, SessionLink};
use ksp_base::{Env, Object, js, own, rules_id};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

// The end of a shortened name: _ and this many hex characters of the hash.
const HASH_LENGTH: usize = 8;

const INSTRUCTIONS: &str = "Run commands on the ssh servers, Kubernetes clusters, local folders and service targets (databases, queues and HTTP APIs) of every project the user has running. A target is named PROJECT/TARGET, for example \"shop/web1\". Call list_targets first. Every call is checked against a per-target allowlist and logged. If a project is not running, ask the user to run \"ksproxy start --project NAME\", or \"ksproxy start --all-projects\" for every project.";
const INVALID_TARGET: &str = "invalid target: this server names a target PROJECT/TARGET, for example \"shop/web1\". Call list_targets for the names.";
const INVALID_PROJECT: &str = "invalid arguments: project must be the name of a project, as list_targets gives it";
const NONE_RUNNING: &str = "No project is running. Ask the user to run `ksproxy start --all-projects` in their terminal, or `ksproxy start --project NAME` for one project.";
const TARGET_ARGUMENT: &str = "Target as PROJECT/TARGET, as list_targets names it";
const PROJECT_ARGUMENT: &str = "Show only this project, by the name list_targets gives it";

/// The project and the target of a name `PROJECT/TARGET`, project None for default. None for anything else: a name
/// without a project is never guessed.
pub fn parse_name(text: &Value) -> Option<(Option<String>, String)> {
    let (project, target) = text.as_str()?.split_once('/')?;
    if target.contains('/') || !paths::is_project_name(project) || !is_target_name(target) {
        return None;
    }
    let project = (project != PROJECT_DEFAULT).then(|| project.to_owned());
    Some((project, target.to_owned()))
}

/// The name that `parse_name` reads.
pub fn full_name(project: Option<&str>, target: &str) -> String {
    format!("{}/{target}", project.unwrap_or(PROJECT_DEFAULT))
}

/// The name of one tool of a proxied MCP server: `PROJECT__TARGET__TOOL`, or a shortened one of at most 50
/// characters, when the plain name is longer or the project's name holds `__`. It fails as `sha256` does, which it
/// does not.
pub fn direct_name(project: Option<&str>, target: &str, tool: &str) -> Result<String, &'static str> {
    let owner = project.unwrap_or(PROJECT_DEFAULT);
    let plain = format!("{owner}__{target}__{tool}");
    if !owner.contains("__") && js::len(&plain) <= MAX_NAME {
        return Ok(plain);
    }
    let hash = rules_id::sha256(js::stringify(&json!([owner, target, tool])).as_bytes())?;
    let hex: String = hash.iter().take(HASH_LENGTH / 2).map(|b| format!("{b:02x}")).collect();
    Ok(format!("{}_{hex}", short_start(&plain)))
}

// The start of a shortened name: the plain one with each run of _ as one _, cut, without a _ at its end.
fn short_start(plain: &str) -> String {
    let mut once = String::new();
    for c in plain.chars() {
        if !(c == '_' && once.ends_with('_')) {
            once.push(c);
        }
    }
    let cut = js::slice(&once, 0, Some(i64::try_from(MAX_NAME - HASH_LENGTH - 1).unwrap_or(0)));
    cut.strip_suffix('_').unwrap_or(&cut).to_owned()
}

// What a name of `direct_name` holds: a plain one holds __, a shortened one ends with _ and the hash.
fn is_direct_name(name: &str) -> bool {
    let hex = |b: &u8| b.is_ascii_digit() || (b'a'..=b'f').contains(b);
    let tail = name
        .len()
        .checked_sub(HASH_LENGTH + 1)
        .and_then(|at| name.as_bytes().get(at..));
    name.contains("__") || tail.is_some_and(|t| t.first() == Some(&b'_') && t.iter().skip(1).all(hex))
}

fn failed(text: impl Into<String>) -> Answer {
    Answer {
        text: text.into(),
        is_error: true,
    }
}

// The answer for a project that is not running. It is the same for a project that does not exist.
fn not_running(root: &Env, project: Option<&str>) -> String {
    let who = project.map_or_else(|| "the default project".to_owned(), |p| format!("project \"{p}\""));
    // The start command of a project name that keeps the rule cannot fail.
    let start = paths::start_command(&with_project(root, project)).unwrap_or_default();
    format!("{who} is not running. Ask the user to run `{start}` in their terminal.")
}

// A project that has an inventory file, with its inventory.
struct Known {
    project: Option<String>,
    env: Env,
    // With its kinds; None when it cannot be read.
    inventory: Option<(Kinds, Object)>,
}

struct Inventories {
    projects: Vec<Known>,
    problem: Option<String>,
}

/// A call of one project, which reads the session of the project when it runs, not before.
pub struct ProjectCall {
    /// None for the default project.
    pub project: Option<String>,
    target: String,
    word: String,
    // The answer while the project is not running.
    gone: String,
    tool: String,
    args: Value,
    // A tool of an MCP server: the name the agent used, for a session that no longer has the tool.
    unknown: Option<String>,
}

/// Where a call goes, before it runs.
pub enum Route {
    /// It reaches no project and no log.
    Answer(Answer),
    /// `list_targets`: every project, or the one given, None in it for the default.
    List(Option<Option<String>>),
    Call(Box<ProjectCall>),
}

/// What answers for every running project. The inventories and the sessions are read again at each question.
pub struct AllProjects<'a> {
    kinds: &'a Kinds,
    link: &'a dyn SessionLink,
    root: Env,
    load_inventory: &'a LoadInventory,
    stderr: &'a Stderr<'a>,
    key_file: &'a KeyFile,
}

impl<'a> AllProjects<'a> {
    /// A project that `env` names chooses nothing.
    pub fn new(
        kinds: &'a Kinds,
        link: &'a dyn SessionLink,
        env: &Env,
        load_inventory: &'a LoadInventory,
        stderr: &'a Stderr<'a>,
        key_file: &'a KeyFile,
    ) -> Self {
        AllProjects {
            kinds,
            link,
            root: with_project(env, None),
            load_inventory,
            stderr,
            key_file,
        }
    }

    fn inventories(&self) -> Inventories {
        let (names, problem) = project_names(&self.root);
        let projects = names
            .into_iter()
            .map(|project| {
                let env = with_project(&self.root, project.as_deref());
                let inventory = inventory_for_tools(self.kinds, &env, self.load_inventory)
                    .ok()
                    .flatten();
                Known {
                    project,
                    env,
                    inventory,
                }
            })
            .collect();
        Inventories { projects, problem }
    }

    // The kinds of every project in one: those of ksproxy, then one for each name of an own kind, of each project's
    // inventory, or of its session when the inventory cannot be read. There is one tool for a name: its text is the one
    // of the projects when all are equal, else "PROJECT: text" for each. The texts by tool name come with the kinds.
    fn union_kinds(&self, known: &Inventories) -> (Kinds, HashMap<&'static str, String>) {
        let mut own: Vec<Arc<dyn Kind>> = Vec::new();
        let mut texts: HashMap<&'static str, Vec<(&str, Value)>> = HashMap::new();
        for known in &known.projects {
            // The folders of a listed project have a name.
            let loaded = known.inventory.clone();
            let kinds = listed_kinds(self.kinds, &known.env, loaded).map_or_else(|_| self.kinds.clone(), |(k, _)| k);
            let project = known.project.as_deref().unwrap_or(PROJECT_DEFAULT);
            for kind in &kinds.0 {
                if kind.base_key() == kind.names().key {
                    continue;
                }
                let found = texts.entry(kind.tool().name).or_insert_with(|| {
                    own.push(kind.clone());
                    Vec::new()
                });
                found.push((project, kind.definition()["description"].clone()));
            }
        }
        let texts = texts.into_iter().map(|(tool, all)| {
            let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
            let same = all.windows(2).all(|two| matches!(two, [a, b] if a.1 == b.1));
            let each = |(project, value): &(&str, Value)| format!("{project}: {}", text(value));
            let joined = match all.first() {
                Some((_, value)) if same => text(value),
                _ => all.iter().map(each).collect::<Vec<_>>().join(" "),
            };
            (tool, joined)
        });
        (self.kinds.with_own(&own), texts.collect())
    }

    // The targets of every inventory in one; None, which lists the tool of every kind, when one of them or the projects
    // folder cannot be read.
    fn union(kinds: &Kinds, known: &Inventories) -> Option<Value> {
        if known.problem.is_some() {
            return None;
        }
        let inventories = known
            .projects
            .iter()
            .map(|p| p.inventory.as_ref().map(|(_, targets)| targets));
        let inventories: Option<Vec<&Object>> = inventories.collect();
        let inventories = inventories?;
        let union = kinds.iter().map(|kind| {
            let key = kind.names().key;
            let targets = inventories.iter().filter_map(|i| i.get(key).and_then(Value::as_array));
            let targets: Vec<Value> = targets.flatten().cloned().collect();
            (key.to_owned(), Value::Array(targets))
        });
        Some(Value::Object(union.collect()))
    }

    // The tools of the MCP servers of the running projects, by their names here, in order. A name that comes twice is
    // left out.
    fn direct(&self, known: &Inventories) -> Vec<(String, Option<String>, SessionTool)> {
        let owners: Vec<(Option<String>, Env)> = if known.problem.is_none() {
            known
                .projects
                .iter()
                .filter(|p| {
                    may_have_mcp(p.inventory.as_ref().map(|(_, targets)| targets))
                        && is_project_folder(&self.root, p.project.as_deref())
                })
                .map(|p| (p.project.clone(), p.env.clone()))
                .collect()
        } else {
            live_sessions(&self.root)
                .into_iter()
                .map(|live| (live.project, live.env))
                .collect()
        };
        let mut found = Vec::new();
        for (project, env) in owners {
            for item in tools::direct_tools(self.kinds, &env, None) {
                if let Ok(name) = direct_name(project.as_deref(), &item.target, &item.tool) {
                    found.push((name, project.clone(), item));
                }
            }
        }
        let mut count: HashMap<&str, u32> = HashMap::new();
        for (name, ..) in &found {
            *count.entry(name).or_default() += 1;
        }
        let twice: HashSet<String> = count
            .iter()
            .filter(|(_, n)| **n > 1)
            .map(|(name, _)| (*name).to_owned())
            .collect();
        found.retain(|(name, ..)| !twice.contains(name));
        found
    }

    /// Where a call goes. `args` is the object of the call.
    pub fn route(&self, name: &str, args: &Value) -> Route {
        if name == "list_targets" {
            return list_route(args);
        }
        let kind = self.kinds.by_tool(name);
        // The tool of an own kind, NAME_exec, needs no list: the session of the project of the target decides.
        let own = own::own_name_of_tool(self.kinds, name).filter(|_| kind.is_none());
        let Some(word) = kind.map(|kind| kind.names().word).or(own) else {
            return self.direct_route(name, args);
        };
        let name_key = kind.map_or("target", |kind| kind.tool().name_key);
        let Some(full) = args.get(name_key).filter(|v| v.is_string()) else {
            return Route::Answer(failed(format!("invalid arguments: {name_key} must be a string")));
        };
        let Some((project, target)) = parse_name(full) else {
            return Route::Answer(failed(INVALID_TARGET));
        };
        let mut args = args.clone();
        if let Some(args) = args.as_object_mut() {
            args.insert(name_key.to_owned(), target.as_str().into());
        }
        Route::Call(Box::new(ProjectCall {
            gone: not_running(&self.root, project.as_deref()),
            project,
            target,
            word: word.to_owned(),
            tool: name.to_owned(),
            args,
            unknown: None,
        }))
    }

    // A tool of an MCP server is looked up by its whole name in the list that `tools` gives, and the name is never
    // split. It runs under the name that its session has for it.
    fn direct_route(&self, name: &str, args: &Value) -> Route {
        let unknown = format!("unknown tool: {name}");
        let found = is_direct_name(name)
            .then(|| self.direct(&self.inventories()).into_iter().find(|(n, ..)| n == name))
            .flatten();
        let word = self.kinds.by_key("mcp").map(|kind| kind.names().word);
        let (Some((_, project, item)), Some(word)) = (found, word) else {
            return Route::Answer(failed(unknown));
        };
        let Some(tool) = item.definition.get("name").and_then(Value::as_str) else {
            return Route::Answer(failed(unknown));
        };
        Route::Call(Box::new(ProjectCall {
            project,
            target: item.target,
            word: word.to_owned(),
            gone: unknown.clone(),
            tool: tool.to_owned(),
            args: args.clone(),
            unknown: Some(unknown),
        }))
    }

    /// Runs what `route` found.
    pub async fn run(&self, route: Route, how: How) -> Answer {
        match route {
            Route::Answer(answer) => answer,
            Route::List(only) => tools::contain_future(self.list(only, how))
                .await
                .unwrap_or_else(|| Err(tools::UNCARRIED.to_owned()))
                .unwrap_or_else(|problem| failed(format!("internal error: {problem}"))),
            Route::Call(call) => self.run_call(*call, how).await,
        }
    }

    async fn run_call(&self, call: ProjectCall, how: How) -> Answer {
        // A project folder that is a link is never followed.
        if !is_project_folder(&self.root, call.project.as_deref()) {
            return failed(call.gone);
        }
        let env = with_project(&self.root, call.project.as_deref());
        let mut context = CallContext::new(self.kinds, self.link, &env, self.stderr, self.key_file);
        context.origin = how.origin;
        if how.stdio {
            context.leave.clone_from(&how.signal);
            context.watch_session = true;
        }
        context.signal = how.signal;
        context.view = View {
            prefix: Some(full_name(call.project.as_deref(), "")),
            gone: Some(call.gone),
        };
        let mut answer = tools::call_tool(&call.tool, &call.args, &context).await;
        // Only the exact start that `callTool` and start write for this call gets the full name: the output of a
        // program never is at the start, since a line of its own comes before it.
        let start = format!("REFUSED ({} {}): ", call.word, call.target);
        if let Some(rest) = answer.text.strip_prefix(&start) {
            let full = full_name(call.project.as_deref(), &call.target);
            answer.text = format!("REFUSED ({} {full}): {rest}", call.word);
        }
        match call.unknown {
            Some(unknown) if answer.text == format!("unknown tool: {}", call.tool) => failed(unknown),
            _ => answer,
        }
    }

    // Every running project, or only the one given. A session that cannot be shown fails the whole answer.
    async fn list(&self, only: Option<Option<String>>, how: How) -> Result<Answer, String> {
        let mut running = live_sessions(&self.root);
        running.retain(|live| only.as_ref().is_none_or(|only| *only == live.project));
        if running.is_empty() {
            let text = only.map_or_else(
                || NONE_RUNNING.to_owned(),
                |project| not_running(&self.root, project.as_deref()),
            );
            return Ok(Answer { text, is_error: false });
        }
        let lists = running.iter().map(|live| self.list_one(live, how.origin.as_ref()));
        let targets: Vec<Vec<Value>> = tools::join_all(lists.collect())
            .await
            .into_iter()
            .collect::<Result<_, _>>()?;
        let projects: Vec<Value> = running
            .iter()
            .map(|live| {
                let mut project = Object::new();
                let name = live.project.as_deref().unwrap_or(PROJECT_DEFAULT);
                project.insert("name".into(), name.into());
                if let Some(started) = live.session.get("startedAt") {
                    project.insert("startedAt".into(), started.clone());
                }
                Value::Object(project)
            })
            .collect();
        let out = json!({"projects": projects, "targets": targets.concat()});
        Ok(Answer {
            text: js::stringify_pretty(&out),
            is_error: false,
        })
    }

    // The targets of one project with their full names, and for an mcp target the names that its tools have here.
    async fn list_one(&self, live: &projects::LiveSession, origin: Option<&Object>) -> Result<Vec<Value>, String> {
        let empty = Object::new();
        let session = live.session.as_object().unwrap_or(&empty);
        let shown = tools::listed_targets(self.kinds, session, &live.env, self.stderr, origin, None).await?;
        shown
            .into_iter()
            .map(|target| listed_here(live.project.as_deref(), target))
            .collect()
    }

    /// The tools of this server: the fixed ones for every inventory together, then those of the MCP servers.
    pub fn tool_list(&self) -> Vec<Value> {
        let known = self.inventories();
        let (kinds, texts) = self.union_kinds(&known);
        let union = Self::union(&kinds, &known);
        let fixed = tools::tool_definitions(&kinds, union.as_ref(), &[], None);
        let direct = self.direct(&known);
        fixed
            .into_iter()
            .map(|definition| fixed_definition(&kinds, &texts, definition))
            .chain(
                direct
                    .iter()
                    .map(|(name, project, item)| direct_definition(name, project.as_deref(), item)),
            )
            .collect()
    }
}

// The definition of a fixed tool as this server lists it: the target argument says PROJECT/TARGET, `list_targets` takes
// a project, and the tool of an own kind has the text of the projects.
fn fixed_definition(kinds: &Kinds, texts: &HashMap<&'static str, String>, mut definition: Value) -> Value {
    let kind = definition
        .get("name")
        .and_then(Value::as_str)
        .and_then(|n| kinds.by_tool(n));
    if let Some(text) = kind.and_then(|kind| texts.get(kind.tool().name)) {
        definition["description"] = text.as_str().into();
    }
    let properties = definition
        .get_mut("inputSchema")
        .and_then(|s| s.get_mut("properties"))
        .and_then(Value::as_object_mut);
    let Some(properties) = properties else {
        return definition;
    };
    match kind {
        None => {
            let project = json!({"type": "string", "description": PROJECT_ARGUMENT});
            properties.insert("project".into(), project);
        }
        Some(kind) => {
            if let Some(target) = properties.get_mut(kind.tool().name_key).and_then(Value::as_object_mut) {
                target.insert("description".into(), TARGET_ARGUMENT.into());
            }
        }
    }
    definition
}

fn list_route(args: &Value) -> Route {
    match args.get("project") {
        None => Route::List(None),
        Some(Value::String(project)) if paths::is_project_name(project) => {
            let only = (project != PROJECT_DEFAULT).then(|| project.clone());
            Route::List(Some(only))
        }
        Some(_) => Route::Answer(failed(INVALID_PROJECT)),
    }
}

// The definition of a tool of an MCP server for the agent: its name here, and a description that starts with the full
// name of its target and the name the server gives the tool, in place of the start that ksproxy start wrote.
fn direct_definition(name: &str, project: Option<&str>, item: &SessionTool) -> Value {
    let description = item
        .definition
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let written = format!("[from the MCP server \"{}\"]", item.target);
    let rest = description
        .strip_prefix(&written)
        .map_or_else(|| format!(" {description}"), str::to_owned);
    let full = full_name(project, &item.target);
    json!({
        "name": name,
        "description": format!("[from the MCP server \"{full}\", tool \"{}\"]{rest}", item.tool),
        "inputSchema": item.definition.get("inputSchema").cloned().unwrap_or_default(),
    })
}

// A target of one project as `list_targets` shows it here.
fn listed_here(project: Option<&str>, target: Value) -> Result<Value, String> {
    const UNPRINTABLE: &str = "Cannot convert object to primitive value";
    let Value::Object(mut target) = target else {
        return Ok(target);
    };
    let short = match target.get("name") {
        None => "undefined".to_owned(),
        Some(name) => tools::js_string(name).ok_or(UNPRINTABLE)?,
    };
    if let Some(Value::Array(names)) = target.get_mut("tools") {
        // TARGET__TOOL: a target name holds no _, so the tool is all that follows it.
        let skip = i64::try_from(js::len(&short) + 2).unwrap_or(i64::MAX);
        *names = names
            .iter()
            .filter_map(|name| {
                let tool = js::slice(name.as_str()?, skip, None);
                direct_name(project, &short, &tool).ok().map(Value::from)
            })
            .collect();
    }
    let full = full_name(project, &short).into();
    if target.contains_key("name") {
        target.insert("name".into(), full);
    } else {
        // Where `name: t.name` of the list stands, after the kind.
        target.shift_insert(usize::from(target.contains_key("kind")), "name".into(), full);
    }
    Ok(Value::Object(target))
}

/// The stamp of the tool list for every project: it changes with `inventory.json`, the projects folder and each project
/// file, and with the project folders, the files of their sessions and the processes that sessions name. It reads no
/// inventory and starts no program.
#[derive(Default)]
pub struct StampOfAll {
    sessions: Mutex<HashMap<Option<String>, SessionStamp>>,
}

// What is there, or the text of the error: a file that cannot be looked at changes a stamp, and never hides what
// changes elsewhere.
fn or_error<T: Into<Value>>(found: std::io::Result<T>) -> Value {
    found.map_or_else(|error| format!("{:?}", error.kind()).into(), Into::into)
}

impl StampOfAll {
    pub fn stamp(&self, env: &Env) -> Result<String, String> {
        let root = with_project(env, None);
        let folder = paths::projects_dir(&root)?;
        let listed = project_file_names(&root);
        let mut files = vec![paths::inventory_path(&root)?, folder.clone()];
        files.extend(
            listed
                .names
                .iter()
                .map(|name| js::path::join(&[&folder, &format!("{name}.json")])),
        );
        let files: Vec<Value> = files.iter().map(|file| or_error(file_stamp(file))).collect();
        let mut sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        let states: Vec<Value> = std::iter::once(None)
            .chain(project_folders(&root).into_iter().map(Some))
            .map(|project| {
                let stamped = paths::session_dir(&with_project(&root, project.as_deref()))
                    .map_err(std::io::Error::other)
                    .and_then(|dir| sessions.entry(project.clone()).or_default().stamp(&dir));
                json!([project, or_error(stamped)])
            })
            .collect();
        Ok(js::stringify(&json!([listed.names, listed.problem, files, states])))
    }
}

impl Backend for AllProjects<'_> {
    fn instructions(&self) -> Result<String, String> {
        Ok(INSTRUCTIONS.to_owned())
    }

    fn tools(&self) -> Result<Vec<Value>, String> {
        Ok(self.tool_list())
    }

    fn call<'a>(&'a self, name: &'a str, args: &'a Value, how: How) -> Boxed<'a, Answer> {
        let route = self.route(name, args);
        Box::pin(self.run(route, how))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The parts of a shortened name that need no hash (test/all-projects-names.test.js).
    #[test]
    fn a_shortened_name_starts_as_the_plain_one_with_single_underscores() {
        assert_eq!(short_start("a__b__c__d"), "a_b_c_d");
        let long = format!("shop__jira__{}__{}", "t".repeat(30), "u".repeat(20));
        assert_eq!(short_start(&long), format!("shop_jira_{}", "t".repeat(30)));
        assert!(is_direct_name("a__b") && is_direct_name("x_0123abcd") && is_direct_name("_00000000"));
        for no in ["x_0123abc", "x0123abcde", "x_0123ABCD", "x_0123abcg", "a_b"] {
            assert!(!is_direct_name(no), "{no}");
        }
    }
}
