//! test/start-rule-tester.test.js at the program: the rule test of the page of a real `ksproxy start --view`.

#[path = "../../start/tests/support/agent.rs"]
mod agent;
mod web;

use std::io::{Read, Write};
use std::net::TcpStream;

use ksp_base::js;
use serde_json::{Value, json};
use web::{Start, World, wait};

const ALLOW: [&str; 2] = ["hello", "say *"];
const BLOCK: [&str; 1] = ["say secret"];
const MARKERS: [&str; 2] = ["mkcwd-zq", "mkenv-zq"];

// One test of the rules as the page sends it: the answer, without the headers.
fn ask(port: u16, key: &str, body: &Value) -> Value {
    let body = js::stringify(body);
    let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
    socket.set_read_timeout(Some(web::LIMIT)).unwrap();
    let text = format!(
        "POST /api/test HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\n\
         Origin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(text.as_bytes()).unwrap();
    let mut got = String::new();
    socket.read_to_string(&mut got).ok();
    // The page takes at most five tests a second.
    std::thread::sleep(std::time::Duration::from_millis(210));
    let (_, answer) = got
        .split_once("\r\n\r\n")
        .unwrap_or_else(|| panic!("no answer: {got:?}"));
    js::parse(answer).unwrap_or_else(|_| panic!("no JSON: {got}"))
}

// A body of the page: each mode has its own fields, and no others.
fn one(project: &str, mode: &str, kind: &str, name: &str, input: Value) -> Value {
    let mut body = json!({"mode": mode, "project": project, "kind": kind, "name": name});
    if mode == "try" {
        body["input"] = input;
    }
    body
}

// The place of the newest log line of the page whose command is this.
fn place_of(picture: &str, command: &str) -> String {
    let mut lines = picture.lines().filter_map(|line| js::parse(line).ok());
    let found = lines.rfind(|line| line["t"] == "log" && line["command"] == command);
    js::to_text(&found.unwrap_or_else(|| panic!("no line of {command}: {picture}"))["at"])
}

fn ready(start: &Start, wanted: &str) {
    assert!(
        wait(|| start.said().contains(wanted).then_some(())).is_some(),
        "no {wanted:?}: {}",
        start.said()
    );
}

#[test]
fn the_page_of_start_tries_a_command_reads_a_line_and_gets_examples_with_no_audit_entry_and_no_field() {
    let world = World::new("{}");
    let cwd = format!("{}/mkcwd-zq", world.folder);
    std::fs::create_dir(&cwd).unwrap();
    let inventory = json!({
        "command": [{"name": "tool", "program": "/bin/echo", "env": {"MARK": {"fromEnv": "MKENV_ZQ"}},
            "env": {"MARK": {"fromEnv": "MKENV_ZQ"}}, "allow": ALLOW, "block": BLOCK}],
        "local": [{"name": "infra", "cwd": cwd, "description": "a folder", "allow": ["ls"]},
            {"name": "gone", "cwd": format!("{}/not-there", world.folder), "description": "not there",
            "allow": ["ls"]}],
    });
    std::fs::write(format!("{}/c/inventory.json", world.folder), js::stringify(&inventory)).unwrap();
    let mut world = world;
    world.env.insert("MKENV_ZQ".into(), "mkenv-zq".into());
    let mut start = Start::new(&world, &["start", "--all", "--view"]);
    let (port, key) = start.page();
    ready(&start, "2 up");
    // A call of an agent, whose line of the log the page then shows.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let call = json!({"target": "tool", "command": "hello"});
    let called = runtime.block_on(agent::call(&world.env, "command_exec", call));
    assert!(!called.is_error, "{}", called.text);
    let picture = web::get(port, "/api/stream", &key, "\"command\":\"hello\"");
    let place = place_of(&picture, "hello");
    let log = world.log();
    let said = start.said();
    let mut answers = Vec::new();
    let mut tried = |mode: &str, kind: &str, name: &str, input: Value| {
        let answer = ask(port, &key, &one("default", mode, kind, name, input));
        answers.push(answer.clone());
        answer
    };

    let allowed = tried("try", "cmd", "tool", json!("say there"));
    assert_eq!(
        (
            &allowed["ok"],
            &allowed["verdict"],
            &allowed["ruleAt"],
            &allowed["rule"],
            &allowed["by"]
        ),
        (
            &json!(true),
            &json!("allowed"),
            &json!("allow[1]"),
            &json!("say *"),
            &json!("allow")
        ),
        "{allowed}"
    );
    assert_eq!(allowed["text"], "say there");
    assert!(
        allowed["marks"].as_array().is_some_and(|marks| !marks.is_empty()),
        "{allowed}"
    );
    let blocked = tried("try", "cmd", "tool", json!("say secret"));
    assert_eq!(blocked["by"], "block", "{blocked}");
    // A line of the log: the rule text and its time come from the rules history that this start wrote.
    let line = ask(port, &key, &json!({"mode": "line", "project": "default", "at": place}));
    assert_eq!(
        (&line["why"], &line["rule"], &line["text"]),
        (&Value::Null, &json!("hello"), &json!("hello")),
        "{line}"
    );
    assert!(line["ts"].is_string(), "{line}");
    assert!(
        line["marks"].as_array().is_some_and(|marks| !marks.is_empty()),
        "{line}"
    );
    let examples = tried("examples", "cmd", "tool", Value::Null);
    let inputs: Vec<&Value> = examples["examples"]["allowed"]
        .as_array()
        .unwrap_or_else(|| panic!("{examples}"))
        .iter()
        .map(|one| &one["input"])
        .collect();
    assert!(inputs.contains(&&json!("hello")), "{examples}");
    // A target of this start that did not open: closed; a line of it says so too.
    let closed = tried("try", "loc", "gone", json!("ls"));
    assert_eq!(
        closed,
        json!({"ok": false, "code": "closed", "error": "the target is not open"})
    );
    let unknown = tried("try", "cmd", "nope", json!("hello"));
    assert_eq!(unknown["code"], "unknown_target", "{unknown}");
    let other = ask(port, &key, &one("ops", "try", "cmd", "tool", json!("hello")));
    assert_eq!(other["code"], "unknown_target", "{other}");

    // Nothing was logged, start said nothing, and no answer holds a field of a connection.
    assert_eq!(world.log(), log);
    assert_eq!(start.said(), said);
    answers.push(line);
    let json = js::stringify(&Value::Array(answers));
    for marker in MARKERS {
        assert!(!json.contains(marker), "{marker} in {json}");
        assert!(!said.contains(marker), "{marker} in {said}");
    }
    start.stop();
}

#[test]
fn several_projects_share_one_page_and_each_test_goes_to_the_start_of_its_project() {
    let world = World::new("{}");
    std::fs::create_dir_all(format!("{}/c/projects", world.folder)).unwrap();
    for (project, name) in [("shop", "tool1"), ("ops", "tool2")] {
        let inventory = json!({"command": [{"name": name, "program": "/bin/echo",
            "allow": [format!("{project}-only")]}]});
        std::fs::write(
            format!("{}/c/projects/{project}.json", world.folder),
            js::stringify(&inventory),
        )
        .unwrap();
    }
    let mut start = Start::new(&world, &["start", "--project", "shop,ops", "--all", "--view"]);
    let (port, key) = start.page();
    ready(&start, "2 targets: 2 up");
    for (project, name) in [("shop", "tool1"), ("ops", "tool2")] {
        let input = json!(format!("{project}-only"));
        let answer = ask(port, &key, &one(project, "try", "cmd", name, input));
        assert_eq!(answer["verdict"], "allowed", "{project}: {answer}");
    }
    let crossed = ask(port, &key, &one("shop", "try", "cmd", "tool2", json!("ops-only")));
    assert_eq!(crossed["code"], "unknown_target", "{crossed}");
    start.stop();
}
