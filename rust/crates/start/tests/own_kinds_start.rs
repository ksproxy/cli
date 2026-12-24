//! test/own-kinds-start.test.js, own-kinds-review.test.js and the start of own-whole.test.js: a kind of the owner from a
//! real inventory, in a start, in several projects, with a reviewer and a call of the agent.

#[path = "support/agent.rs"]
mod agent;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ksp_base::js;
use ksp_base::traits::Boxed;
use ksp_inventory::select::Item;
use ksp_start::screen_host::{Connect, Registered, ScreenHost};
use ksp_start::start::StartOptions;
use ksp_start::table::ChosenName;
use ksp_start::targets::Picker;
use serde_json::{Value, json};
use session::{World, run};

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// A reviewer on 127.0.0.1 that approves a command that reads and refuses one that deletes.
fn reviewer() -> String {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let address = listener.local_addr().expect("an address").to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            std::thread::spawn(move || answer(stream));
        }
    });
    address
}

fn answer(stream: std::net::TcpStream) {
    let mut reader = BufReader::new(stream);
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) == 0 {
            return;
        }
        if js::trim_end(&header).is_empty() {
            break;
        }
        if let Some((name, value)) = js::trim_end(&header).split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = js::trim(value).parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    let body = js::parse(&String::from_utf8_lossy(&body)).unwrap_or_default();
    let subject = body["messages"][1]["content"].as_str().unwrap_or_default();
    let subject = js::parse(subject).unwrap_or_default();
    let command = js::stringify(&subject["command"]);
    let verdict = if command.contains("delete") { "deny" } else { "allow" };
    let content = js::stringify(&json!({"verdict": verdict, "certainty": "sure", "reason": "stand-in"}));
    let answer = js::stringify(&json!({"choices": [{"message": {"content": content}}]}));
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        answer.len()
    );
    reader.get_mut().write_all(format!("{head}{answer}").as_bytes()).ok();
}

// The CLI of the owner, in the folder of the world, and the kinds that name it.
fn kinds_of(world: &World) -> Value {
    let program = world.folder.at("shopctl");
    std::fs::write(&program, "#!/bin/sh\necho \"ran $*\"\n").expect("the CLI");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("a program");
    json!({ "shop": { "program": program, "label": "sh", "description": "the shop" } })
}

fn write_inventory(world: &World, file: &str, inventory: &Value) {
    let path = world.folder.at(file);
    std::fs::write(&path, js::stringify(inventory)).expect("written");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("private");
}

#[derive(Default)]
struct Screen(Mutex<Option<Registered>>);

impl ScreenHost for Screen {
    fn targets(&self, _: &[ChosenName]) {}
    fn register(&self, project: Registered) {
        *lock(&self.0) = Some(project);
    }
    fn connect(&self, _: Connect) {}
    fn open(&self) -> Result<(), String> {
        Ok(())
    }
    fn close(&self) {}
}

async fn until(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(60), "waited for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_of_an_own_kind_is_recorded_reviewed_called_and_stays_up() {
    let mut world = World::new(&json!({}));
    let kinds = kinds_of(&world);
    let url = format!("http://{}/v1", reviewer());
    write_inventory(
        &world,
        "c/inventory.json",
        &json!({
            "reviewers": { "r": { "baseUrl": url, "model": "made-up" } },
            "kinds": kinds,
            "targets": { "shop": [{ "name": "shop-eu", "allow": ["orders list"],
                "review": { "reviewer": "r", "policy": "reads only" } }] },
        }),
    );
    // The health round asks the state of the target of the own kind too.
    world.env.insert("KSPROXY_HEALTH_MS".into(), "1000".into());
    let screen = Arc::new(Screen::default());
    let given = screen.clone();
    let running = run(
        &world.env,
        StartOptions {
            all: true,
            ..StartOptions::default()
        },
        |host| {
            host.screen = Some(given);
        },
    );
    running.ready().await;

    let session = world.session().expect("a session");
    assert_eq!(session["targets"][0]["kind"], "shop");
    assert_eq!(
        session["kinds"],
        json!([{ "name": "shop", "label": "sh", "description": "the shop" }])
    );
    let md = std::fs::read_to_string(world.state("session/AGENT.md")).expect("AGENT.md");
    assert!(md.contains("shop_exec"), "{md}");

    let ask = |command: &str| {
        let env = world.env.clone();
        let args = json!({ "target": "shop-eu", "command": command });
        async move { agent::call(&env, "shop_exec", args).await }
    };
    let listed = ask("orders list").await;
    assert!(
        !listed.is_error && listed.text.contains("ran orders list"),
        "{}",
        listed.text
    );
    let approved = ask("orders show").await;
    assert!(
        !approved.is_error && approved.text.contains("ran orders show"),
        "{}",
        approved.text
    );
    let refused = ask("orders delete").await;
    assert!(
        refused.is_error && refused.text.starts_with("REFUSED (shop shop-eu): "),
        "{}",
        refused.text
    );
    assert!(!refused.text.contains("review not available"), "{}", refused.text);

    until("the screen", || lock(&screen.0).is_some()).await;
    let item = lock(&screen.0)
        .as_ref()
        .map(|one| one.item.clone())
        .expect("registered");
    let shop = item("shop-eu").expect("the target");
    assert_eq!((shop.kind.as_str(), shop.base.as_deref()), ("shop", Some("command")));

    tokio::time::sleep(Duration::from_millis(2500)).await;
    let (code, out, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(!format!("{out}{err}").contains("DOWN"), "{out}{err}");
}

/// Answers each question with the first item.
#[derive(Default)]
struct First(Mutex<VecDeque<String>>);

impl Picker for First {
    fn pick<'a>(&'a self, title: &'a str, _: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        lock(&self.0).push_back(title.to_owned());
        Box::pin(async { Ok(Some(vec![0])) })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn projects_that_hold_only_an_own_kind_are_picked_and_opened_by_start_many() {
    let world = World::new(&json!({}));
    let kinds = kinds_of(&world);
    ksp_base::paths::ensure_dir(&world.folder.at("c/projects")).expect("the folder");
    for name in ["ops", "web"] {
        write_inventory(
            &world,
            &format!("c/projects/{name}.json"),
            &json!({ "kinds": kinds, "targets": { "shop": [{ "name": format!("{name}-shop"), "allow": ["x"] }] } }),
        );
    }
    let picker = Arc::new(First::default());
    let given = picker.clone();
    let run = term::launch_many(
        &world.env,
        &[Some("ops"), Some("web")],
        true,
        StartOptions::default(),
        term::plain(),
        move |host, _| host.hooks.picker = Some(given),
    );
    for name in ["ops", "web"] {
        let file = world.state(&format!("p/{name}/session/session.json"));
        until("its session", || {
            std::fs::read_to_string(&file).is_ok_and(|text| text.contains(&format!("{name}-shop")))
        })
        .await;
    }
    assert_eq!(lock(&picker.0).len(), 2, "one question for each project");
    let (code, _, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
}
