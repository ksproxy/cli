//! A kind of the owner against what Node did with it (tests/own/make.mjs): AGENT.md, the tool lists, the calls of
//! `ksproxy mcp`, of a caller of `ksproxy expose`, of `ksproxy start` and of the server of every project, with their
//! log lines, and the list of `expose`. The texts of the kinds are Node's: their own parts write and test them.

use ksp_agent::agent_md::agent_md_text;
use ksp_agent::all_projects::AllProjects;
use ksp_agent::expose::{Only, count_text, expose_problem, exposed_of, parse_expose, unknown_kind};
use ksp_agent::mcp::{LIST_POLL, ListWatch, OneList, OneProject, listed_tools, serve};
use ksp_agent::mcp_all::serve_all;
use ksp_agent::session_tools::SessionStamp;
use ksp_agent::tools::{BrokerContext, CallContext, OpenState, OpenTarget, Review, answer_call, call_tool};
use ksp_base::allowlist::{Allow, decide, tokenize_ssh_command};
use ksp_base::block::block_refusal;
use ksp_base::checks::{self, InventoryError};
use ksp_base::traits::{
    Boxed, CallCtx, Certainty, Decided, Kind, Kinds, Names, OpenCtx, OpenFailed, Opened, Performed, RecordCtx,
    Reviewed, Tool, ValidateCtx,
};
use ksp_base::{Env, Object, js, own, paths};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

mod common;
use common::{Link, World, recorded_kinds, unpack};

const NO_KEY: fn(&Env) -> Option<String> = |_| None;

fn cases() -> Value {
    js::parse(&unpack(include_bytes!("own/cases.json.gz"))).expect("JSON")
}

fn text(value: &Value) -> &str {
    value.as_str().expect("a text")
}

fn list(value: &Value) -> &[Value] {
    value.as_array().expect("a list")
}

// A kind with the texts that Node's kind gave. An own one decides and runs as the recorded `echo` targets do.
struct Told {
    inner: Arc<dyn Kind>,
    cases: Arc<Value>,
    // Of an own kind, its definition with the description of this file.
    own: Option<Value>,
}

impl Told {
    fn written(&self) -> &Value {
        let key = self.inner.names().key;
        match self.own {
            Some(_) => &self.cases["own"][key],
            None => list(&self.cases["fixed"])
                .iter()
                .find(|kind| kind["key"] == key)
                .expect("the kind"),
        }
    }
}

fn words(value: Option<&Value>) -> Vec<String> {
    let items = value.and_then(Value::as_array).into_iter().flatten();
    items.filter_map(|v| v.as_str().map(str::to_owned)).collect()
}

impl Kind for Told {
    fn names(&self) -> &'static Names {
        self.inner.names()
    }
    fn tool(&self) -> &'static Tool {
        self.inner.tool()
    }
    fn base_key(&self) -> &'static str {
        self.inner.base_key()
    }
    fn own_kind(
        &self,
        name: &str,
        label: Option<&str>,
        description: Option<&str>,
        definition: &Object,
    ) -> Option<Arc<dyn Kind>> {
        let inner = self.inner.own_kind(name, label, description, definition)?;
        let mut told = self.cases["own"][name]["definition"].clone();
        if let Some(description) = description {
            told["description"] = description.into();
        }
        Some(Arc::new(Told {
            inner,
            cases: self.cases.clone(),
            own: Some(told),
        }))
    }
    fn definition(&self) -> Value {
        self.own.clone().unwrap_or_else(|| self.inner.definition())
    }
    fn listed(&self) -> bool {
        self.own.is_some() || self.inner.listed()
    }
    fn brokered(&self) -> bool {
        self.own.is_some() || self.inner.brokered()
    }
    fn tool_bullet(&self) -> &'static str {
        own::intern(text(&self.written()["bullet"]))
    }
    fn cut_hint(&self) -> Option<&'static str> {
        self.written()["hint"].as_str().map(own::intern)
    }
    fn agent_section(&self, target: &Object) -> String {
        let key = js::stringify(&Value::Object(target.clone()));
        text(&self.cases["sections"][key.as_str()]).to_owned()
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, _: &str, _: &mut ValidateCtx<'_>) -> checks::Checked<Object> {
        Ok(entry.clone())
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        String::new()
    }
    fn open<'a>(&'a self, _: &'a Object, _: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        unreachable!("nothing is opened")
    }
    fn record(&self, opened: &Opened, _: &RecordCtx<'_>) -> Object {
        opened.target.clone()
    }
    fn down_message(&self, _: &Object, state: &str, _: &Opened) -> String {
        state.to_owned()
    }
    fn back_message(&self) -> &'static str {
        ""
    }
    fn decide(&self, target: &Object, input: &Value, _: &Env) -> Decided {
        let words_of = match tokenize_ssh_command(&js::to_text(input)) {
            Ok(words) => words,
            Err(error) => return error.into(),
        };
        let blocked = block_refusal(&words_of, &words(target.get("block")));
        let ruled = blocked.unwrap_or_else(|| decide(&words_of, &Allow::Rules(words(target.get("allow")))));
        Decided {
            argv: Some(words_of),
            ..ruled.into()
        }
    }
    fn perform<'a>(
        &'a self,
        target: &'a Object,
        decided: &'a Decided,
        _: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> {
        let mut said = words(target.get("args"));
        said.extend(decided.argv.clone().unwrap_or_default());
        Box::pin(async move {
            Ok(Performed {
                exit_code: Some(0),
                stdout: format!("{}\n", said.join(" ")),
                ..Performed::default()
            })
        })
    }
}

// The kinds of ksproxy, as `ksproxy mcp` and `expose` have them.
fn kinds(cases: &Arc<Value>) -> Kinds {
    let told = recorded_kinds().0.into_iter().map(|inner| {
        Arc::new(Told {
            inner,
            cases: cases.clone(),
            own: None,
        }) as Arc<dyn Kind>
    });
    Kinds(told.collect())
}

// What `loadInventory` gives: the kinds and the targets of one read.
fn load_of(kinds: &Kinds) -> impl Fn(&str) -> Result<(Kinds, Object), InventoryError> + Send + Sync + 'static {
    let kinds = kinds.clone();
    move |file: &str| {
        let written = std::fs::read_to_string(file).map_err(|e| InventoryError(e.to_string()))?;
        let raw = js::parse(&written).map_err(|_| InventoryError("not valid".to_owned()))?;
        let targets = raw["targets"].as_object().cloned().expect("targets");
        Ok((own::raw_kinds(&kinds, &raw), targets))
    }
}

fn session(recorded: &Value) -> Value {
    let mut session = recorded.clone();
    session["pid"] = std::process::id().into();
    session
}

fn world(name: &str, cases: &Value) -> World {
    let world = World::new(name);
    world.dir.write("cfg/inventory.json", text(&cases["inventory"]));
    world.write_session(&session(&cases["session"]));
    world
}

// The log since the last look, as make.mjs keeps it.
fn logged(world: &World, file: &str) -> Vec<String> {
    let file = world.dir.at(file);
    let written = std::fs::read_to_string(&file).unwrap_or_default();
    std::fs::remove_file(file).ok();
    let line = |line: &str| {
        let Ok(Value::Object(mut entry)) = js::parse(line) else {
            panic!("no entry: {line}")
        };
        entry.shift_remove("ts");
        for (key, value) in [("callId", json!("ID")), ("durationMs", json!(0))] {
            if entry.contains_key(key) {
                entry.insert(key.into(), value);
            }
        }
        js::stringify(&entry.into())
    };
    written.lines().map(line).collect()
}

const LOG: &str = "st/logs/audit.log";

fn texts(value: &Value) -> Vec<&str> {
    list(value).iter().map(text).collect()
}

async fn served(world: &World, kinds: &Kinds, lines: &Value) -> Vec<String> {
    let load = load_of(kinds);
    let link = Link::unheard();
    let backend = OneProject {
        kinds,
        link: &link,
        env: &world.env,
        load_inventory: &load,
        stderr: &|_| {},
        key_file: &NO_KEY,
        only: None,
    };
    let watch = ListWatch::new(OneList {
        kinds,
        env: &world.env,
        load_inventory: &load,
        session: SessionStamp::default(),
    });
    let input: String = texts(lines).iter().map(|line| format!("{line}\n")).collect();
    let mut output = Vec::new();
    let (_send, mut signals) = tokio::sync::mpsc::unbounded_channel();
    let code = serve(input.as_bytes(), &mut output, &backend, watch, LIST_POLL, &mut signals).await;
    assert_eq!(code, 0);
    let written = String::from_utf8(output).expect("text");
    written.lines().map(str::to_owned).collect()
}

#[test]
fn agent_md_is_that_of_node() {
    let cases = Arc::new(cases());
    let kinds = kinds(&cases);
    let written = agent_md_text(&kinds, &cases["session"]);
    assert_eq!(written, text(&cases["agentMd"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn ksproxy_mcp_lists_calls_and_logs_as_node() {
    let cases = Arc::new(cases());
    let (kinds, world) = (kinds(&cases), world("rec-one", &cases));
    let got = served(&world, &kinds, &cases["one"]["input"]).await;
    assert_eq!(got, texts(&cases["one"]["output"]));
    assert_eq!(logged(&world, LOG), texts(&cases["one"]["audit"]));
    // A file that cannot be read: the own kinds are those of the session.
    world.dir.write("cfg/inventory.json", "{");
    let got = served(&world, &kinds, &cases["broken"]["input"]).await;
    assert_eq!(got, texts(&cases["broken"]["output"]));
    assert_eq!(logged(&world, LOG), texts(&cases["broken"]["audit"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_caller_of_expose_is_answered_and_logged_as_node() {
    let cases = Arc::new(cases());
    let (kinds, world) = (kinds(&cases), world("rec-expose", &cases));
    let entries = parse_expose(&kinds, &["default/shop/shop-eu"]).expect("entries");
    let only: Only = exposed_of(Some(&entries), None).expect("something");
    let listener = &cases["listener"];
    let tools = listed_tools(&kinds, &world.env, &load_of(&kinds), Some(&only)).expect("a list");
    assert_eq!(js::stringify(&tools.into()), js::stringify(&listener["tools"]));
    let link = Link::unheard();
    for recorded in list(&listener["calls"]) {
        let say = |line: &str| world.say(line);
        let mut context = CallContext::new(&kinds, &link, &world.env, &say, &NO_KEY);
        context.only = Some(only.clone());
        context.origin = json!({"from": "192.0.2.7", "client": "made-up"}).as_object().cloned();
        let answer = call_tool(text(&recorded["name"]), &recorded["args"], &context).await;
        let got = json!({"text": answer.text, "isError": answer.is_error});
        assert_eq!(got, recorded["answer"], "{recorded}");
        assert_eq!(logged(&world, LOG), texts(&recorded["audit"]), "{recorded}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_inside_start_is_answered_reviewed_and_logged_as_node() {
    let cases = Arc::new(cases());
    let (ksproxy, world) = (kinds(&cases), world("rec-start", &cases));
    // `start` holds the kinds of its inventory.
    let raw = js::parse(text(&cases["inventory"])).expect("JSON");
    let kinds = own::raw_kinds(&ksproxy, &raw);
    let session = session(&cases["session"]);
    let open: HashMap<String, Arc<OpenTarget>> = list(&session["targets"])
        .iter()
        .map(|record| {
            let target = record.as_object().expect("a target").clone();
            let key = format!("{}:{}", text(&record["kind"]), text(&record["name"]));
            let opened = Opened {
                target: target.clone(),
                ..Opened::default()
            };
            let open = OpenTarget {
                target,
                secrets: Env::new(),
                opened: Arc::new(opened),
                running: None,
                cut: None,
            };
            (key, Arc::new(open))
        })
        .collect();
    let (_stop, signal) = tokio::sync::watch::channel(false);
    for recorded in list(&cases["start"]) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        let review: Box<Review> = Box::new(move |subject| -> Boxed<'static, Reviewed> {
            seen.lock().expect("the lock").push(subject);
            Box::pin(async {
                Reviewed::Approved {
                    certainty: Certainty::Sure,
                    reason: "it only reads".to_owned(),
                }
            })
        });
        let say = |line: &str| world.say(line);
        let context = BrokerContext {
            kinds: &kinds,
            session: &session,
            env: &world.env,
            signal: signal.clone(),
            review: &*review,
            stderr: &say,
            platform: paths::PLATFORM,
            key_file: &NO_KEY,
        };
        let request = json!({"kind": recorded["kind"], "name": recorded["name"], "input": recorded["input"],
            "timeoutSeconds": 30});
        let find = |key: &str| open.get(key).cloned().map(OpenState::Open);
        let answer = answer_call(&request, find, &context).await;
        let got = json!({"text": answer.text, "isError": answer.is_error});
        assert_eq!(got, recorded["answer"], "{recorded}");
        assert_eq!(*asked.lock().expect("the lock"), list(&recorded["asked"]), "{recorded}");
        assert_eq!(logged(&world, LOG), texts(&recorded["audit"]), "{recorded}");
    }
}

// The entries of the calls, then those of list_targets, which run beside them.
fn lists_last(mut log: Vec<&str>) -> Vec<&str> {
    log.sort_by_key(|line| line.starts_with("{\"event\":\"list\""));
    log
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_of_every_project_is_answered_and_logged_as_node() {
    let cases = Arc::new(cases());
    let (kinds, world) = (kinds(&cases), world("rec-all", &cases));
    world.dir.write("cfg/projects/p1.json", text(&cases["second"]));
    let other = js::stringify(&session(&cases["other"]));
    world.dir.write("st/p/p1/session/session.json", other);
    std::fs::create_dir_all(world.dir.at("st/p/p1/logs")).expect("the folder");
    let (load, link) = (load_of(&kinds), Link::unheard());
    let all = AllProjects::new(&kinds, &link, &world.env, &load, &|_| {}, &NO_KEY);
    let lines = texts(&cases["all"]["input"]);
    let input: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let mut output = Vec::new();
    let (_send, mut signals) = tokio::sync::mpsc::unbounded_channel();
    let code = serve_all(input.as_bytes(), &mut output, &all, &world.env, LIST_POLL, &mut signals).await;
    assert_eq!(code, 0);
    let written = String::from_utf8(output).expect("text");
    // Calls of different projects answer as they end: the same lines, in any order.
    let (mut got, mut want): (Vec<&str>, Vec<&str>) = (written.lines().collect(), texts(&cases["all"]["output"]));
    got.sort_unstable();
    want.sort_unstable();
    assert_eq!(got, want);
    for (i, file) in [LOG, "st/p/p1/logs/audit.log"].into_iter().enumerate() {
        let log = logged(&world, file);
        let log = lists_last(log.iter().map(String::as_str).collect());
        assert_eq!(log, lists_last(texts(&cases["all"]["audit"][i])), "{file}");
    }
}

#[test]
fn the_list_of_expose_is_read_as_node() {
    let cases = Arc::new(cases());
    let kinds = kinds(&cases);
    let loaded = |name: &str| {
        let raw = js::parse(text(&cases[name])).expect("JSON");
        let targets = raw["targets"].as_object().cloned().expect("targets");
        (own::raw_kinds(&kinds, &raw), targets)
    };
    let inventories = HashMap::from([(None, loaded("inventory")), (Some("p1".to_owned()), loaded("second"))]);
    for recorded in list(&cases["expose"]) {
        let entries = match parse_expose(&kinds, &texts(&recorded["words"])) {
            Ok(entries) => entries,
            Err(error) => {
                assert_eq!(recorded["error"], error.as_str(), "{recorded}");
                continue;
            }
        };
        let unknown = unknown_kind(&kinds, &entries, &inventories);
        assert_eq!(json!(unknown), recorded["unknown"], "{recorded}");
        let problem = expose_problem(&kinds, &entries, &inventories);
        assert_eq!(json!(problem), recorded["problem"], "{recorded}");
        let counts = [None, Some("p1".to_owned())].map(|project| {
            let (own, targets) = &inventories[&project];
            exposed_of(Some(&entries), project.as_deref()).map(|only| count_text(own, &only, targets))
        });
        assert_eq!(json!(counts), recorded["counts"], "{recorded}");
    }
}
