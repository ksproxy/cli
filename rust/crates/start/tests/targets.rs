//! The selection of targets, and what `doctor` and `expose` take with it (`ksp_start::targets`).

mod support;

use std::os::fd::AsRawFd;
use std::sync::Mutex;

use ksp_base::Env;
use ksp_base::traits::Boxed;
use ksp_inventory::inventory::{Inventory, validate_inventory};
use ksp_inventory::select::Item;
use ksp_start::input::Input;
use ksp_start::signals::ProcessSignals;
use ksp_start::targets::{
    EVERY_RUNNING, Named, NotLoaded, Picker, choose_targets, chosen_names, load_project, name_of, not_running, picker,
    running_session, served_envs, without_variables,
};
use serde_json::{Value, json};
use support::{kept, pipe, type_into};

fn inventory_of(raw: &Value) -> Inventory {
    validate_inventory(raw, &ksp_kinds::all()).expect("a valid inventory")
}

fn example() -> Inventory {
    inventory_of(&json!({
        "targets": {
            "ssh": [
                { "name": "web1", "host": "web1.example.com", "allow": ["uptime"], "description": "the front" },
                { "name": "web2", "host": "web2.example.com", "allow": ["uptime"] }
            ],
            "http": [{ "name": "api", "baseUrl": "https://api.example.com", "allow": ["GET /v1/*"] }]
        }
    }))
}

// A folder of a test, removed at its end.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("ksp-start-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("a folder");
        Folder(dir.canonicalize().expect("its real path"))
    }

    fn path(&self) -> &str {
        self.0.to_str().expect("a UTF-8 path")
    }

    fn env(&self) -> Env {
        Env::from([
            ("HOME".to_owned(), self.path().to_owned()),
            ("XDG_CONFIG_HOME".to_owned(), format!("{}/config", self.path())),
            ("XDG_STATE_HOME".to_owned(), format!("{}/state", self.path())),
        ])
    }

    fn write(&self, file: &str, text: &str) {
        let file = std::path::Path::new(file);
        std::fs::create_dir_all(file.parent().expect("a parent")).expect("its folder");
        std::fs::write(file, text).expect("written");
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn inventory_file(env: &Env, project: Option<&str>) -> String {
    ksp_base::paths::inventory_path(&ksp_base::paths::with_project(env, project)).expect("a path")
}

#[test]
fn an_inventory_of_a_project_loads_or_says_why() {
    let folder = Folder::new("load");
    let env = folder.env();
    let kinds = ksp_kinds::all();
    folder.write(
        &inventory_file(&env, Some("shop")),
        r#"{ "targets": { "ssh": [{ "name": "web1", "host": "web1.example.com", "allow": [] }] } }"#,
    );
    let loaded = load_project(&kinds, Some("shop"), &env).ok().expect("loads");
    assert_eq!(loaded.targets()["ssh"][0]["name"], "web1");
    match load_project(&kinds, None, &env) {
        Err(NotLoaded::Inventory(text)) => assert!(text.contains("inventory"), "{text}"),
        _ => panic!("a missing file is an inventory error"),
    }
    match load_project(&kinds, Some("No Such"), &env) {
        Err(NotLoaded::Other(text)) => assert!(text.starts_with("--project: a project name"), "{text}"),
        _ => panic!("a broken name is thrown"),
    }
}

#[test]
fn a_running_session_is_found_by_its_live_process() {
    let folder = Folder::new("running");
    let env = folder.env();
    let shop = ksp_base::paths::with_project(&env, Some("shop"));
    let dir = ksp_base::paths::session_dir(&shop).expect("a folder");
    folder.write(
        &format!("{dir}/session.json"),
        &format!("{{\"pid\":{}}}", std::process::id()),
    );
    assert_eq!(
        running_session(Some("shop"), &env).expect("live")["pid"],
        u64::from(std::process::id())
    );
    assert!(running_session(None, &env).is_none());
    let mut running = Vec::new();
    let idle = not_running(&[None, Some("shop".to_owned())], &env, &mut |project, pid| {
        running.push((project.map(str::to_owned), pid));
    });
    assert_eq!(idle, [None]);
    assert_eq!(running, [(Some("shop".to_owned()), i64::from(std::process::id()))]);
}

#[test]
fn what_expose_serves_has_no_credential_of_any_listed_project() {
    let kinds = ksp_kinds::all();
    let one = inventory_of(&json!({ "targets": { "ssh": [
        { "name": "web1", "host": "web1.example.com", "passwordEnv": "WEB1_PASSWORD", "allow": [] }
    ] } }));
    let env = Env::from([
        ("WEB1_PASSWORD".to_owned(), "made-up".to_owned()),
        ("OTHER".to_owned(), "kept".to_owned()),
    ]);
    let projects = [None, Some("shop".to_owned())];
    let empty = inventory_of(&json!({ "targets": {} }));
    let served = served_envs(&kinds, &projects, &[&empty, &one], &env);
    for project in &projects {
        let got = &served[project];
        assert!(!got.contains_key("WEB1_PASSWORD"));
        assert_eq!(got.get("OTHER").map(String::as_str), Some("kept"));
        assert_eq!(ksp_base::paths::project_of(got).expect("a name"), project.as_deref());
    }
    assert_eq!(without_variables(&env, &[]), env);
    assert_eq!(without_variables(&env, &["OTHER".to_owned()]).len(), 1);
    assert_eq!((name_of(None), name_of(Some("shop"))), ("default", "shop"));
    assert_eq!(EVERY_RUNNING, "every project is already running");
}

fn one_item() -> [Item; 1] {
    [Item {
        label: "web1".to_owned(),
        hint: Some("the front".to_owned()),
    }]
}

#[tokio::test(flavor = "multi_thread")]
async fn the_picker_of_a_pipe_asks_with_numbers_on_stderr() {
    let (read, mut write) = pipe();
    let input = Input::from_fd(read.as_raw_fd());
    let (io, out, err) = kept();
    let signals = ProcessSignals::listen().expect("listen");
    let picker = picker(&input, &io, &signals);
    type_into(&mut write, "1\n");
    let got = picker.pick("Which ssh targets?", &one_item()).await;
    assert_eq!(got, Ok(Some(vec![0])));
    assert_eq!(out.text(), "");
    assert_eq!(
        err.text(),
        "Which ssh targets?\n  1) web1  the front\nChoose (numbers like 1,3 or \"all\", empty for none): "
    );
}

// Raw mode is one for the whole process: the one test of this binary that sets it.
#[tokio::test(flavor = "multi_thread")]
async fn the_picker_of_a_terminal_takes_keys_and_a_stop_signal_cancels_it() {
    use ksp_start::signals::Signal;

    let (mut screen, side, _quiet) = support::terminal();
    let input = Input::from_fd(side.as_raw_fd());
    let (io, _out, err) = kept();
    let signals = ProcessSignals::listen().expect("listen");
    let picker = picker(&input, &io, &signals);
    let shown = |text: &'static str, times: usize| {
        let err = err.clone();
        async move {
            let started = std::time::Instant::now();
            while err.text().matches(text).count() < times {
                assert!(started.elapsed().as_secs() < 60, "not shown: {text}");
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        }
    };
    let items = one_item();
    let (got, ()) = tokio::join!(picker.pick("Which?", &items), async {
        shown("Which?", 1).await;
        type_into(&mut screen, " \r");
    });
    assert_eq!(got, Ok(Some(vec![0])));
    assert!(err.text().contains("[x] web1  the front"), "{}", err.text());
    let (got, ()) = tokio::join!(picker.pick("Again?", &items), async {
        shown("Again?", 1).await;
        signals.send(Signal::Terminate);
    });
    assert_eq!(got, Ok(None));
}

/// Answers each question with the next of its answers, and keeps what it was asked.
struct Answers {
    given: Mutex<Vec<Option<Vec<usize>>>>,
    asked: Mutex<Vec<(String, Vec<String>)>>,
}

impl Picker for Answers {
    fn pick<'a>(&'a self, title: &'a str, items: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        let shown = items
            .iter()
            .map(|item| format!("{}|{}", item.label, item.hint.clone().unwrap_or_default()))
            .collect();
        self.asked.lock().expect("a lock").push((title.to_owned(), shown));
        let answer = self.given.lock().expect("a lock").remove(0);
        Box::pin(async move { Ok(answer) })
    }
}

fn answers(given: Vec<Option<Vec<usize>>>) -> Answers {
    Answers {
        given: Mutex::new(given),
        asked: Mutex::default(),
    }
}

fn names(selection: &ksp_start::targets::Selection) -> Vec<String> {
    selection
        .targets
        .iter()
        .map(|(kind, target)| format!("{}:{}", kind.names().key, target["name"].as_str().unwrap_or("")))
        .collect()
}

fn named(pairs: &[(&str, &[&str])]) -> Named {
    Named {
        kinds: pairs
            .iter()
            .map(|(kind, names)| ((*kind).to_owned(), names.iter().map(|n| (*n).to_owned()).collect()))
            .collect(),
        ports: None,
    }
}

#[tokio::test]
#[ignore = "needs owner_ports and table of rust-start-rows"]
async fn all_named_and_picked_targets() {
    let kinds = ksp_kinds::all();
    let inventory = example();
    let all = choose_targets(&kinds, &inventory, true, &Named::default(), None)
        .await
        .expect("all");
    assert_eq!(names(&all), ["ssh:web1", "ssh:web2", "http:api"]);

    let some = choose_targets(&kinds, &inventory, false, &named(&[("ssh", &["web2"])]), None)
        .await
        .expect("named");
    assert_eq!(names(&some), ["ssh:web2"]);
    let unknown = choose_targets(&kinds, &inventory, false, &named(&[("ssh", &["web9"])]), None).await;
    assert_eq!(
        unknown.err().expect("unknown"),
        "unknown ssh target \"web9\"; known ssh targets: web1, web2"
    );

    let none = choose_targets(&kinds, &inventory, false, &Named::default(), None).await;
    let error = none.err().expect("no terminal");
    assert!(error.starts_with("no targets selected: use --ssh"), "{error}");
    assert!(error.ends_with("or --all when not running in a terminal"), "{error}");

    let picks = answers(vec![Some(vec![0, 1]), Some(vec![1]), Some(vec![0])]);
    let picked = choose_targets(&kinds, &inventory, false, &Named::default(), Some(&picks))
        .await
        .expect("picked");
    assert_eq!(names(&picked), ["ssh:web2", "http:api"]);
    assert_eq!(
        picks.asked.lock().expect("a lock").as_slice(),
        [
            (
                "Which kinds of proxy?".to_owned(),
                vec!["ssh|2 server(s)".to_owned(), "http|1 service(s)".to_owned()]
            ),
            (
                "Which ssh targets?".to_owned(),
                vec!["web1|the front".to_owned(), "web2|".to_owned()]
            ),
            ("Which http targets?".to_owned(), vec!["api|".to_owned()]),
        ]
    );
    let chosen = chosen_names(Some("shop"), &picked);
    assert_eq!(chosen.len(), 2);
    assert_eq!((chosen[0].target.as_str(), chosen[0].kind.as_str()), ("web2", "ssh"));
    assert_eq!(chosen[0].project.as_deref(), Some("shop"));

    let cancelled = choose_targets(&kinds, &inventory, false, &Named::default(), Some(&answers(vec![None])))
        .await
        .expect("cancelled");
    assert!(cancelled.targets.is_empty() && cancelled.ports.is_empty());
}
