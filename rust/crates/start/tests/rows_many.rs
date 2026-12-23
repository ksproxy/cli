//! test/start-many.test.js: several projects in one start, through start itself, with the stand-in ssh. Where a test of
//! the JavaScript has its test-only vault kind, the test-only echo kind stands here: a third target of shop.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/kubectl.rs"]
mod kubectl;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use ksp_agent::tools::{CallContext, call_tool};
use ksp_base::broker::Answer;
use ksp_base::stand_ins::EchoKind;
use ksp_base::traits::Boxed;
use ksp_base::traits::Kinds;
use ksp_base::{Env, js};
use ksp_inventory::select::Item;
use ksp_start::signals::Signal;
use ksp_start::start::{Host, StartOptions};
use ksp_start::targets::{Named, Picker};
use ksp_wire::log_format::parse_log_format;

use serde_json::{Value, json};
use session::World;
use term::{Shape, Term, env_of, launch_many, launch_many_typed, plain, project};

const ADD_EVERY: &str = "Connect your agent (once): ksproxy mcp-template claude --all-projects";

fn kinds() -> Kinds {
    let mut kinds = ksp_kinds::all();
    kinds.0.push(Arc::new(EchoKind));
    kinds
}

fn with_echo(host: &mut Host, _: &Env) {
    host.kinds = Arc::new(kinds());
}

// An ssh server and a local folder in shop and ops, named alike, and an echo target in shop only.
fn inventory_of(world: &World, who: &str, echo: bool) -> Value {
    let cwd = world.folder.at(&format!("proj-{who}"));
    std::fs::create_dir_all(&cwd).expect("the folder");
    std::fs::write(format!("{cwd}/who.txt"), format!("{who} files\n")).expect("written");
    let mut inventory = json!({
        "ssh": [{"name": "web1", "host": format!("web1.{who}.example"), "description": format!("{who} web box"),
            "allow": ["uptime", "cat *"]}],
        "local": [{"name": "infra", "cwd": cwd, "description": format!("{who} repo"), "allow": ["cat *"]}],
    });
    if echo && who == "shop" {
        inventory["echo"] = json!([{"name": "v1", "description": "shop vault", "allow": ["say *"]}]);
    }
    inventory
}

// The default inventory, and shop and ops, in one config folder.
fn world_of(echo: bool) -> World {
    let world = World::new(
        &json!({"ssh": [{"name": "web1", "host": "web1.example.com", "description": "web box",
        "allow": ["uptime", "fail", "cat *"]}]}),
    );
    for who in ["shop", "ops"] {
        project(&world, who, &inventory_of(&world, who, echo));
    }
    world
}

fn environment(world: &World) -> Env {
    env_of(world, &[("KSPROXY_HEALTH_MS", "60000")])
}

fn all() -> StartOptions {
    StartOptions {
        all: true,
        ..StartOptions::default()
    }
}

fn many(env: &Env, names: &[&str], options: StartOptions, shape: Shape) -> Term {
    let projects: Vec<Option<&str>> = names.iter().map(|name| (*name != "default").then_some(*name)).collect();
    launch_many(env, &projects, false, options, shape, with_echo)
}

fn every(env: &Env, options: StartOptions, shape: Shape) -> Term {
    launch_many(env, &[None, Some("ops"), Some("shop")], true, options, shape, with_echo)
}

fn tag(name: &str) -> String {
    if name.is_empty() {
        String::new()
    } else {
        format!("[{name}] ")
    }
}

async fn all_ready(term: &Term, names: &[&str]) {
    for name in names {
        term.shows(&format!("{}Leave this running", tag(name))).await;
    }
}

// The call of an agent in a project. The stand-in ssh runs its command in sh.
async fn call(env: &Env, name: Option<&str>, tool: &str, args: Value) -> Answer {
    let mut env = env.clone();
    env.insert("KSPROXY_FAKE_SHELL".into(), "1".into());
    if let Some(name) = name {
        env.insert("KSPROXY_PROJECT".into(), name.into());
    }
    let kinds = kinds();
    let stderr = |_: &str| {};
    let context = CallContext::new(
        &kinds,
        &ksp_wire::broker::Link,
        &env,
        &stderr,
        &ksp_wire::listen_status::key_file,
    );
    call_tool(tool, &args, &context).await
}

// What follows the time of a log line: kind, name, status, and the rest as words. None: no log line.
fn words(line: &str) -> impl Iterator<Item = &str> {
    line.split(' ').filter(|word| !word.is_empty())
}

fn words_of(line: &str) -> Option<Vec<&str>> {
    let mut words = words(line);
    let mut first = words.next()?;
    if first.len() == 8 && first.bytes().all(|b| b.is_ascii_hexdigit()) {
        first = words.next()?;
    }
    let time = first.as_bytes();
    (time.len() == 8 && time[2] == b':' && time[5] == b':').then(|| words.collect())
}

// The log lines of this kind, name and status.
fn logged<'a>(text: &'a str, kind: &str, name: &str, status: &str) -> Vec<&'a str> {
    text.lines()
        .filter(|line| words_of(line).is_some_and(|words| words.starts_with(&[kind, name, status])))
        .collect()
}

#[track_caller]
fn has_log(text: &str, kind: &str, name: &str, status: &str, end: &str) {
    assert!(
        logged(text, kind, name, status).iter().any(|line| line.ends_with(end)),
        "{kind} {name} {status} ...{end}\n{text}"
    );
}

// A row of the table of the opening part.
#[track_caller]
fn has_row(text: &str, kind: &str, status: &str, name: &str, rest: &str) {
    let found = text
        .lines()
        .any(|line| words(line).take(3).eq([kind, status, name]) && words_after(line, 3).starts_with(rest));
    assert!(found, "{kind} {status} {name} {rest}\n{text}");
}

fn words_after(line: &str, count: usize) -> String {
    words(line).skip(count).collect::<Vec<_>>().join(" ")
}

fn is_table_line(line: &str) -> bool {
    let words: Vec<&str> = words(line).collect();
    line.starts_with("KIND  STATUS ")
        || (words.len() > 1 && words[1].starts_with("target") && words[0].parse::<u32>().is_ok())
        || (words.len() > 2 && ["OPENING", "UP", "SKIPPED", "WARN", "REVIEW"].contains(&words[1]))
}

// The lines start_many prints itself: those of no session.
fn own_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|line| {
            !line.is_empty()
                && !["[default] ", "[shop] ", "[ops] "]
                    .iter()
                    .any(|tag| line.starts_with(tag))
                && words_of(line).is_none()
                && !is_table_line(line)
        })
        .collect()
}

fn session_file(world: &World, name: Option<&str>) -> String {
    match name {
        Some(name) => world.state(&format!("p/{name}/session/session.json")),
        None => world.state("session/session.json"),
    }
}

fn session_of(world: &World, name: Option<&str>) -> Option<Value> {
    js::parse(&std::fs::read_to_string(session_file(world, name)).ok()?).ok()
}

fn exists(path: &str) -> bool {
    std::path::Path::new(path).exists()
}

#[tokio::test(flavor = "multi_thread")]
async fn three_projects_with_all_reach_their_own_targets_and_ctrl_c_stops_all_with_0() {
    let world = world_of(true);
    let env = environment(&world);
    let run = many(&env, &["default", "shop", "ops"], all(), plain());
    all_ready(&run, &["default", "shop", "ops"]).await;
    let expected: [(Option<&str>, &[&str]); 3] = [
        (None, &["ssh:web1:web box"]),
        (
            Some("shop"),
            &["ssh:web1:shop web box", "local:infra:shop repo", "echo:v1:shop vault"],
        ),
        (Some("ops"), &["ssh:web1:ops web box", "local:infra:ops repo"]),
    ];
    for (name, targets) in expected {
        let listed = call(&env, name, "list_targets", json!({})).await;
        let listed = js::parse(&listed.text).expect("JSON");
        let listed: Vec<String> = listed["targets"]
            .as_array()
            .expect("targets")
            .iter()
            .map(|t| {
                ["kind", "name", "description"]
                    .map(|key| js::to_text(&t[key]))
                    .join(":")
            })
            .collect();
        assert_eq!(listed, targets, "{name:?}");
        assert_eq!(
            session_of(&world, name).expect("a session")["pid"],
            json!(std::process::id())
        );
    }
    let local = call(
        &env,
        Some("ops"),
        "local_exec",
        json!({"target": "infra", "command": "cat who.txt"}),
    )
    .await;
    assert_eq!(local.text, "exit code: 0\n--- stdout ---\nops files");
    run.shows("cat who.txt").await;
    has_log(&run.out.text(), "loc", "ops/infra", "ok", "cat who.txt");
    assert_eq!(own_lines(&run.out.text()), [ADD_EVERY], "no listener without --listen");
    assert_eq!(own_lines(&run.err.text()), Vec::<&str>::new());
    let (code, _, err) = run.stop().await;
    assert_eq!(code, Ok(0));
    for name in ["default", "shop", "ops"] {
        has_log(&err, "--", name, "CLOSING", "Ctrl-C");
        assert!(
            logged(&err, "--", name, "CLOSED")
                .iter()
                .any(|l| l.contains(" calls: ")),
            "{err}"
        );
        assert!(!exists(&session_file(&world, (name != "default").then_some(name))));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_projects_with_names_of_different_lengths_have_their_columns_in_the_same_places() {
    let world = world_of(true);
    let mut ops = inventory_of(&world, "ops", false);
    ops["ssh"] = json!([{"name": "web-prod", "host": "web1.ops.example", "allow": ["cat *"]}]);
    project(&world, "ops", &ops);
    let env = environment(&world);
    let run = many(&env, &["shop", "ops"], all(), plain());
    all_ready(&run, &["shop", "ops"]).await;
    let ssh = call(
        &env,
        Some("ops"),
        "ssh_exec",
        json!({"server": "web-prod", "command": "cat /dev/null"}),
    )
    .await;
    assert!(!ssh.is_error, "{}", ssh.text);
    let echo = call(
        &env,
        Some("shop"),
        "echo_exec",
        json!({"target": "v1", "command": "say a"}),
    )
    .await;
    assert!(!echo.is_error, "{}", echo.text);
    run.until("the two call lines", |term| {
        term.out.text().lines().filter(|line| words_of(line).is_some()).count() == 4
    })
    .await;
    let (code, out, err) = run.stop().await;
    assert_eq!(code, Ok(0));
    // ops/web-prod is the longest chosen name: the name column is 12 wide on both streams.
    let shown: Vec<&str> = out
        .lines()
        .chain(err.lines())
        .filter(|line| words_of(line).is_some())
        .collect();
    assert!(shown.len() >= 8, "{shown:?}");
    for line in &shown {
        let chars: Vec<char> = line.chars().collect();
        let part = |from: usize, to: usize| chars[from..to.min(chars.len())].iter().collect::<String>();
        assert!(
            part(8, 10) == "  " && ["ssh ", "loc ", "echo", "--  "].contains(&part(10, 14).as_str()),
            "{line:?}"
        );
        let name = part(16, 28);
        let name = js::trim_end(&name);
        let (project, target) = name.split_once('/').unwrap_or((name, ""));
        assert!(["shop", "ops"].contains(&project), "{line:?}");
        assert!(["", "web1", "infra", "v1", "web-prod"].contains(&target), "{line:?}");
        assert!(
            part(28, 30) == "  " && !part(30, 31).trim_ascii().is_empty(),
            "{line:?}"
        );
        if chars.len() > 38 {
            assert!(part(38, 40) == "  " && part(46, 48) == "  ", "{line:?}");
        }
    }
    has_log(
        &out,
        "--",
        "shop",
        "READY",
        &format!("3 targets, pid {}", std::process::id()),
    );
    has_log(
        &out,
        "--",
        "ops",
        "READY",
        &format!("2 targets, pid {}", std::process::id()),
    );
    has_log(&out, "ssh", "ops/web-prod", "ok", "cat /dev/null");
    has_log(&out, "echo", "shop/v1", "ok", "say a");
    // The opening part is one table: the same name column in each row, the descriptions and the counts, no connection.
    has_row(&err, "ssh", "OPENING", "ops/web-prod", "");
    has_row(&err, "ssh", "OPENING", "shop/web1", "shop web box");
    let openings: Vec<String> = std::fs::read_to_string(world.state("p/ops/logs/audit.log"))
        .expect("the log")
        .lines()
        .filter_map(|line| js::parse(line).ok())
        .filter(|entry| entry["event"] == "target_opening" && entry["target"] == "web-prod")
        .map(|entry| js::to_text(&entry["message"]))
        .collect();
    assert!(
        openings.len() == 1 && openings[0].contains("web1.ops.example"),
        "{openings:?}"
    );
    assert!(
        !err.contains("web1.shop.example") && !err.contains("web1.ops.example"),
        "{err}"
    );
    for (kind, name, rest) in [
        ("ssh", "shop/web1", "shop web box 2 rules"),
        ("loc", "shop/infra", "shop repo 1 rule"),
        ("echo", "shop/v1", "shop vault 1 rule"),
        ("ssh", "ops/web-prod", "1 rule"),
        ("loc", "ops/infra", "ops repo 1 rule"),
    ] {
        has_row(&err, kind, "UP", name, rest);
    }
    assert!(err.lines().any(|line| line == "5 targets: 5 up"), "{err}");
    has_log(&err, "--", "shop", "CLOSING", "Ctrl-C");
    has_log(&err, "--", "ops", "CLOSED", "1 calls: 1 ok, 0 failed, 0 denied");
    // No log line has the prefix of its project; every other line keeps it.
    for line in out.lines().chain(err.lines()).filter(|line| !line.is_empty()) {
        assert!(
            !(line.starts_with('[') && words_of(&line[line.find(' ').unwrap_or(0)..]).is_some()),
            "{line:?}"
        );
        assert!(
            words_of(line).is_some()
                || is_table_line(line)
                || line.starts_with("[shop] ")
                || line.starts_with("[ops] ")
                || line == ADD_EVERY,
            "{line:?}"
        );
    }
    assert!(!err.contains("can change the inventory"), "{err}");
    assert!(out.contains("[shop] Session folder: "), "{out}");
}

#[tokio::test(flavor = "multi_thread")]
async fn each_log_line_is_cut_at_the_width_of_its_stream_as_it_is_then() {
    let world = world_of(true);
    let env = env_of(&world, &[("KSPROXY_HEALTH_MS", "60000"), ("NO_COLOR", "")]);
    // Standard error is a terminal of 60 columns, standard output a file: never coloured, cut at 240.
    let shape = Shape {
        tty: false,
        ..Shape::default()
    };
    let run = many(&env, &["shop", "ops"], all(), shape);
    run.err.tty_now(60);
    all_ready(&run, &["shop", "ops"]).await;
    // Slashes pad the command to a long one that still ends well.
    let long = format!("cat {}dev/null", "/".repeat(166));
    let answer = call(
        &env,
        Some("ops"),
        "ssh_exec",
        json!({"server": "web1", "command": long}),
    )
    .await;
    assert!(!answer.is_error, "{}", answer.text);
    run.shows(&long).await;
    // The terminal is resized to 200 columns once the first CLOSED line is written.
    run.err.on_write(Box::new(|text, screen| {
        if text.contains(" CLOSED ") {
            screen.resized.store(200, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(())
    }));
    let (code, out, err) = run.stop().await;
    assert_eq!(code, Ok(0));
    let plain_of = |line: &str| {
        ["\u{1b}[31m", "\u{1b}[32m", "\u{1b}[33m", "\u{1b}[0m"]
            .iter()
            .fold(line.to_owned(), |line, code| line.replace(code, ""))
    };
    // The table is cut at 60 too, and its status is coloured.
    let table: Vec<&str> = err.lines().filter(|line| is_table_line(&plain_of(line))).collect();
    assert!(table.len() >= 8, "{table:?}");
    assert!(
        table.iter().all(|line| plain_of(line).chars().count() <= 60),
        "{table:?}"
    );
    let up = "ssh   \u{1b}[32mUP\u{1b}[0m       ops/web1 ";
    assert!(table.iter().any(|line| line.starts_with(up)), "{table:?}");
    // The name column is 10 wide: the numbers of the CLOSED line start at character 47, so 14 characters are left.
    let closed: Vec<&str> = err.lines().filter(|line| line.contains("CLOSED")).collect();
    assert_eq!(closed.len(), 2, "{err}");
    // Either project closes first: its line is cut at 60, the other is whole. stderr is a terminal: each row has its id.
    assert!(closed.iter().all(|line| line.starts_with("          ")), "{closed:?}");
    assert!(
        closed[0].ends_with('…') && closed[0].chars().count() == 60,
        "{:?}",
        closed[0]
    );
    assert!(
        closed[1].ends_with(" calls: 1 ok, 0 failed, 0 denied")
            || closed[1].ends_with(" calls: 0 ok, 0 failed, 0 denied"),
        "{:?}",
        closed[1]
    );
    // The file: no colour, and the call line whole.
    assert!(!out.contains('\u{1b}'), "{out}");
    let called = logged(&out, "ssh", "ops/web1", "ok");
    assert!(called.len() == 1 && called[0].ends_with(&long), "{out}");
    has_log(
        &out,
        "--",
        "shop",
        "READY",
        &format!("3 targets, pid {}", std::process::id()),
    );
}

fn formatted(pattern: &str) -> StartOptions {
    StartOptions {
        log_format: Some(parse_log_format(pattern).expect("a pattern")),
        ..all()
    }
}

// The limits of a start whose test checks that a fast open shows no OPENING row.
fn no_late_opening(host: &mut Host, env: &Env) {
    with_echo(host, env);
    host.limits.opening_ms = 600_000;
}

#[tokio::test(flavor = "multi_thread")]
async fn json_with_two_projects_is_one_object_a_line_its_project_first() {
    let world = world_of(true);
    let env = environment(&world);
    let run = launch_many(
        &env,
        &[Some("shop"), Some("ops")],
        false,
        formatted("json"),
        plain(),
        no_late_opening,
    );
    all_ready(&run, &["shop", "ops"]).await;
    let ssh = call(
        &env,
        Some("ops"),
        "ssh_exec",
        json!({"server": "web1", "command": "cat /dev/null"}),
    )
    .await;
    assert!(!ssh.is_error, "{}", ssh.text);
    run.shows(r#""command":"cat /dev/null""#).await;
    let (code, out, err) = run.stop().await;
    assert_eq!(code, Ok(0));
    let objects = |text: &str| -> Vec<Value> {
        let mut objects = Vec::new();
        for line in text.lines().filter(|line| !line.is_empty()) {
            if !line.starts_with('{') {
                assert!(
                    line.starts_with("[shop] ") || line.starts_with("[ops] ") || line == ADD_EVERY,
                    "{line:?}"
                );
                continue;
            }
            assert!(line.starts_with(r#"{"project":"#), "{line}");
            let entry = js::parse(line).expect("JSON");
            let keys: Vec<&String> = entry.as_object().expect("an object").keys().take(2).collect();
            assert_eq!(keys, ["project", "ts"], "{line}");
            objects.push(entry);
        }
        objects
    };
    assert!(!err.contains("can change the inventory"), "{err}");
    let (out, err) = (objects(&out), objects(&err));
    let brief = |entry: &Value| {
        let text = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        let event = entry.get("event").and_then(Value::as_str).unwrap_or("call");
        js::trim_end(&format!("{} {event} {}", text("project"), text("target"))).to_owned()
    };
    let mut said: Vec<String> = out.iter().map(brief).collect();
    said.sort();
    assert_eq!(said, ["ops call web1", "ops session_start", "shop session_start"]);
    let lifecycle: Vec<String> = err.iter().map(brief).collect();
    for (project, targets) in [("shop", &["web1", "infra", "v1"][..]), ("ops", &["web1", "infra"])] {
        for target in targets {
            // Only an ssh target shows its OPENING at once; the others only when their open is slow.
            let opening = lifecycle.contains(&format!("{project} target_opening {target}"));
            assert_eq!(opening, *target == "web1", "{project} {target}: {lifecycle:?}");
            assert!(
                lifecycle.contains(&format!("{project} target_up {target}")),
                "{project} {target}"
            );
        }
        assert!(
            lifecycle.contains(&format!("{project} session_closing")),
            "{lifecycle:?}"
        );
        assert!(lifecycle.contains(&format!("{project} session_end")), "{lifecycle:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pattern_with_two_projects_pads_the_name_to_the_longest_chosen_one() {
    let world = world_of(true);
    let env = environment(&world);
    let options = formatted("{name} {status}");
    let run = launch_many(
        &env,
        &[Some("shop"), Some("ops")],
        false,
        options,
        plain(),
        no_late_opening,
    );
    all_ready(&run, &["shop", "ops"]).await;
    let (code, out, err) = run.stop().await;
    assert_eq!(code, Ok(0));
    let own: Vec<&str> = out
        .lines()
        .chain(err.lines())
        .filter(|l| !l.is_empty() && !l.starts_with("[shop] ") && !l.starts_with("[ops] ") && *l != ADD_EVERY)
        .collect();
    assert!(!own.iter().any(|l| l.contains("can change the inventory")), "{own:?}");
    // shop/infra is the longest chosen name: 10 wide, then one space, then the status, the last field, not padded.
    assert!(own.len() >= 13, "{own:?}");
    for line in &own {
        let name = js::trim_end(&line[..10]);
        let (project, target) = name.split_once('/').unwrap_or((name, ""));
        assert!(
            ["shop", "ops"].contains(&project) && ["", "web1", "infra", "v1"].contains(&target),
            "{line:?}"
        );
        assert!(
            line[10..]
                .strip_prefix(' ')
                .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_uppercase())),
            "{line:?}"
        );
    }
    for line in [
        "shop/web1  UP",
        "shop/infra UP",
        "ops/web1   OPENING",
        "shop       READY",
        "ops        CLOSED",
    ] {
        assert!(own.contains(&line), "{line}: {own:?}");
    }
    // A local target shows no OPENING: its open is not slow.
    assert!(!own.contains(&"ops/infra  OPENING"), "{own:?}");
}

// One project: the command line runs start itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_log_format_with_one_project_is_for_every_log_line() {
    let world = world_of(false);
    let mut env = environment(&world);
    env.insert("KSPROXY_PROJECT".into(), "ops".into());
    let lines = async |options: StartOptions| {
        let run = term::launch(&env, options, plain(), no_late_opening);
        run.begun_or("READY").await;
        let (code, out, err) = run.stop().await;
        assert_eq!(code, Ok(0));
        assert!(out.starts_with("Session folder: "), "{out}");
        (out, err)
    };
    let (out, err) = lines(all()).await;
    has_row(&err, "ssh", "UP", "web1", "ops web box 2 rules");
    has_row(&err, "loc", "UP", "infra", "ops repo 1 rule");
    assert!(
        !err.lines().any(|l| l.contains("infra") && l.contains("OPENING")),
        "{err}"
    );
    has_log(
        &out,
        "--",
        "session",
        "READY",
        &format!("2 targets, pid {}", std::process::id()),
    );

    let (out, err) = lines(formatted("{time} {kind} {target} {status}")).await;
    let said = |text: &str, end: &str| {
        text.lines()
            .any(|l| l.len() > 9 && &l[9..] == end && words_of(l).is_some())
    };
    for end in [
        "ssh  web1    UP",
        "ssh  web1    OPENING",
        "loc  infra   UP",
        "--   session CLOSING",
    ] {
        assert!(said(&err, end), "{end}: {err}");
    }
    assert!(!err.contains("loc  infra   OPENING"), "{err}");
    assert!(said(&out, "--   session READY"), "{out}");

    let (out, err) = lines(formatted("json")).await;
    let objects: Vec<Value> = out
        .lines()
        .chain(err.lines())
        .filter(|l| l.starts_with(r#"{"project""#))
        .map(|l| js::parse(l).expect("JSON"))
        .collect();
    assert!(objects.len() >= 6, "{err}");
    assert!(objects.iter().all(|o| o["project"] == "ops"), "{objects:?}");
    let started: Vec<usize> = objects
        .iter()
        .filter(|o| o["event"] == "session_start")
        .map(|o| o["targets"].as_array().expect("targets").len())
        .collect();
    assert_eq!(started, [2]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_cannot_open_stops_the_others_with_1() {
    let world = world_of(true);
    let cwd = world.folder.at("missing");
    project(
        &world,
        "ops",
        &json!({"local": [{"name": "gone", "cwd": cwd, "allow": ["cat *"]}]}),
    );
    let run = many(&environment(&world), &["shop", "ops"], all(), Shape::default());
    let (code, out, err) = run.ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.lines().any(|l| l == "[ops] nothing could be opened"), "{err}");
    has_log(&err, "--", "shop", "CLOSING", "another project stopped");
    assert!(own_lines(&out).is_empty(), "{out}");
    assert!(!exists(&session_file(&world, Some("shop"))));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ports_of_one_project_come_by_the_flag_and_open_a_cluster_that_is_not_picked() {
    let world = world_of(false);
    let ports: Vec<u16> = {
        let held: Vec<_> = (0..2)
            .map(|_| std::net::TcpListener::bind("127.0.0.1:0").expect("a port"))
            .collect();
        held.iter()
            .map(|l| l.local_addr().expect("its address").port())
            .collect()
    };
    let kubeconfig = world.folder.at("kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("written");
    project(
        &world,
        "kube",
        &json!({
            "kubernetes": [{"name": "k8s-dev", "kubeconfig": kubeconfig, "proxyPort": ports[0], "allow": ["get pods"]}],
            "portforwards": {"kubernetes": [{"name": "cache-ui", "to": "cache.billing.svc:6379", "target": "k8s-dev",
                "localPort": ports[1]}]},
        }),
    );
    let mut env = environment(&world);
    env.insert("KSPROXY_PROJECT".into(), "kube".into());
    kubectl::with_kubectl(&world.folder, &mut env);
    let named = Named {
        kinds: BTreeMap::new(),
        ports: Some(vec!["cache-ui".into()]),
    };
    let options = StartOptions {
        named,
        ..StartOptions::default()
    };
    let run = term::launch(&env, options, Shape::default(), with_echo);
    run.shows(" READY ").await;
    let (code, _, err) = run.stop().await;
    assert_eq!(code, Ok(0));
    has_row(&err, "fwd", "UP", "cache-ui", &format!("127.0.0.1:{}", ports[1]));
    assert!(!err.contains("not picked"), "{err}");
    assert!(
        !err.lines().any(|l| l.starts_with("kube ") && l.contains("k8s-dev")),
        "{err}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_error_of_the_real_output_reaches_every_session() {
    let world = world_of(true);
    let env = environment(&world);
    let run = many(&env, &["shop", "ops"], all(), plain());
    all_ready(&run, &["shop", "ops"]).await;
    run.out.closed.store(true, std::sync::atomic::Ordering::SeqCst);
    // A call gives the output something to write.
    call(
        &env,
        Some("ops"),
        "ssh_exec",
        json!({"server": "web1", "command": "cat /dev/null"}),
    )
    .await;
    let (code, _, err) = run.ended().await;
    assert_eq!(code, Ok(1));
    has_log(&err, "--", "shop", "CLOSING", "output closed");
    has_log(&err, "--", "ops", "CLOSING", "output closed");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_line_of_start_many_itself_that_cannot_be_written_stops_every_session() {
    let world = world_of(false);
    let env = environment(&world);
    let run = launch_many(
        &env,
        &[Some("shop"), Some("ops")],
        false,
        all(),
        Shape::default(),
        |host, env| {
            with_echo(host, env);
        },
    );
    run.out.on_write(Box::new(|text, _| {
        if text.contains("mcp-template") {
            return Err(std::io::Error::other("the terminal is gone"));
        }
        Ok(())
    }));
    let (code, _, err) = run.ended().await;
    assert_eq!(code, Ok(1));
    has_log(&err, "--", "shop", "CLOSING", "output closed");
    has_log(&err, "--", "ops", "CLOSING", "output closed");
}

#[tokio::test(flavor = "multi_thread")]
async fn each_pre_check_stops_before_anything_opens() {
    let world = world_of(true);
    let env = environment(&world);
    let check = async |names: &[&str], message: String| {
        let (code, out, err) = many(&env, names, all(), plain()).ended().await;
        assert_eq!(code, Ok(1), "{names:?}");
        assert_eq!(err, format!("{message}\n"), "{names:?}");
        assert_eq!(out, "");
        for name in ["shop", "ops"] {
            assert!(!exists(&world.state(&format!("p/{name}/s"))), "{name}");
        }
    };
    let missing = world.folder.at("c/projects/nope.json");
    check(
        &["shop", "nope"],
        format!("inventory not found: {missing}; run: ksproxy init --project nope"),
    )
    .await;
    running_elsewhere(&world, Some("ops"));
    let running = format!(
        "a session is already running (pid {}); stop it with Ctrl-C in its terminal",
        std::process::id()
    );
    check(&["shop", "ops"], format!("[ops] {running}")).await;
}

// The session file of a project, as another ksproxy start that is running has written it.
fn running_elsewhere(world: &World, name: Option<&str>) -> String {
    let file = session_file(world, name);
    let folder = file.rsplit_once('/').expect("a folder").0;
    ksp_base::paths::ensure_dir(folder).expect("the folder");
    let session = json!({"version": 1, "pid": std::process::id(), "targets": []});
    std::fs::write(&file, js::stringify(&session)).expect("written");
    file
}

#[derive(Default)]
struct Scripted {
    answers: Mutex<VecDeque<Option<Vec<usize>>>>,
    asked: Mutex<Vec<(String, Vec<String>)>>,
}

impl Scripted {
    fn new(answers: &[Option<&[usize]>]) -> Arc<Scripted> {
        let answers = answers.iter().map(|a| a.map(<[usize]>::to_vec)).collect();
        Arc::new(Scripted {
            answers: Mutex::new(answers),
            asked: Mutex::default(),
        })
    }

    fn titles(&self) -> Vec<String> {
        self.asked.lock().unwrap().iter().map(|a| a.0.clone()).collect()
    }
}

impl Picker for Scripted {
    fn pick<'a>(&'a self, title: &'a str, items: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        let labels = items.iter().map(|item| item.label.clone()).collect();
        self.asked.lock().unwrap().push((title.into(), labels));
        let answer = self.answers.lock().unwrap().pop_front().flatten();
        Box::pin(async move { Ok(answer) })
    }
}

fn picking(env: &Env, projects: &[Option<&str>], every: bool, picker: &Arc<Scripted>) -> Term {
    let picker = picker.clone();
    launch_many(
        env,
        projects,
        every,
        StartOptions::default(),
        plain(),
        move |host, env| {
            with_echo(host, env);
            host.hooks.picker = Some(picker);
        },
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn the_picker_runs_once_for_each_project_and_each_opens_what_was_picked_for_it() {
    let world = world_of(false);
    let env = environment(&world);
    let picker = Scripted::new(&[Some(&[0]), Some(&[0]), Some(&[1]), Some(&[0])]);
    let run = picking(&env, &[Some("shop"), Some("ops")], false, &picker);
    all_ready(&run, &["shop", "ops"]).await;
    let asked = picker.asked.lock().unwrap().clone();
    let wanted: [(&str, &[&str]); 4] = [
        ("[shop] Which kinds of proxy?", &["ssh", "local"]),
        ("[shop] Which ssh targets?", &["web1"]),
        ("[ops] Which kinds of proxy?", &["ssh", "local"]),
        ("[ops] Which local targets?", &["infra"]),
    ];
    assert_eq!(asked.len(), 4, "{asked:?}");
    for ((title, labels), (wanted_title, wanted_labels)) in asked.iter().zip(wanted) {
        assert_eq!(title, wanted_title);
        assert_eq!(labels, wanted_labels);
    }
    for (name, wanted) in [("shop", "ssh:web1"), ("ops", "local:infra")] {
        let session = session_of(&world, Some(name)).expect("a session");
        let targets: Vec<String> = session["targets"]
            .as_array()
            .expect("targets")
            .iter()
            .map(|t| format!("{}:{}", js::to_text(&t["kind"]), js::to_text(&t["name"])))
            .collect();
        assert_eq!(targets, [wanted]);
    }
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_with_nothing_picked_stops_the_list() {
    let world = world_of(false);
    let env = environment(&world);
    let picker = Scripted::new(&[Some(&[0]), Some(&[0]), None]);
    let (code, _, err) = picking(&env, &[Some("shop"), Some("ops")], false, &picker)
        .ended()
        .await;
    assert_eq!(code, Ok(1));
    assert_eq!(err, "[ops] nothing selected\n");
    assert_eq!(
        picker.titles(),
        [
            "[shop] Which kinds of proxy?",
            "[shop] Which ssh targets?",
            "[ops] Which kinds of proxy?"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn several_projects_without_all_each_read_the_keys_of_their_picker_from_the_terminal() {
    let world = world_of(false);
    for who in ["solo", "duo"] {
        project(
            &world,
            who,
            &json!({"ssh": [{"name": "web1", "host": format!("web1.{who}.example"), "allow": ["uptime"]}]}),
        );
    }
    let env = environment(&world);
    let run = launch_many_typed(
        &env,
        &[Some("solo"), Some("duo")],
        StartOptions::default(),
        Shape::default(),
        with_echo,
    );
    for who in ["solo", "duo"] {
        run.until(who, |term| {
            term.err.text().contains(&format!("[{who}] Which ssh targets?"))
        })
        .await;
        run.types("a\r");
    }
    all_ready(&run, &["solo", "duo"]).await;
    assert_eq!(run.stop().await.0, Ok(0));
}

const NOTHING: &str = "no project has anything to open";

fn left_out(name: &str) -> String {
    format!("[{name}] nothing to open: left out")
}

fn skipped(name: &str) -> String {
    format!("[{name}] already running (pid {}): skipped", std::process::id())
}

fn lines_of(text: &str) -> Vec<&str> {
    text.lines().filter(|line| !line.is_empty()).collect()
}

// The lines of a project on stderr: those with its prefix, and its log lines, whose name column names it.
fn lines_with<'a>(err: &'a str, name: &str) -> Vec<&'a str> {
    let named = format!("{name}/");
    err.lines()
        .filter(|line| {
            line.starts_with(&tag(name))
                || words_of(line).is_some_and(|w| w.len() > 1 && (w[1] == name || w[1].starts_with(&named)))
        })
        .collect()
}

fn state_of(world: &World, name: Option<&str>) -> String {
    match name {
        Some(name) => world.state(&format!("p/{name}")),
        None => world.folder.at("s"),
    }
}

fn files_in(world: &World, name: Option<&str>, folder: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(format!("{}/{folder}", state_of(world, name))) else {
        return Vec::new();
    };
    entries
        .map(|e| e.expect("an entry").file_name().to_string_lossy().into_owned())
        .collect()
}

// A project that was ready and stopped: no session file and no socket.
fn assert_stopped(world: &World, name: Option<&str>) {
    assert!(
        !files_in(world, name, "session").contains(&"session.json".to_owned()),
        "{name:?}"
    );
    assert_eq!(files_in(world, name, "s"), Vec::<String>::new(), "{name:?}");
}

fn assert_nothing_left(world: &World, name: &str) {
    assert_eq!(files_in(world, Some(name), "session"), Vec::<String>::new());
    assert_eq!(files_in(world, Some(name), "s"), Vec::<String>::new());
}

// The only target of ops is an ssh server that cannot be reached.
fn without_ops() -> (World, Env) {
    let world = world_of(false);
    project(
        &world,
        "ops",
        &json!({"ssh": [{"name": "web1", "host": "web1.ops.example", "allow": ["uptime"]}]}),
    );
    let mut env = environment(&world);
    env.insert("KSPROXY_FAKE_FAIL".into(), "web1.ops.example".into());
    (world, env)
}

fn default_file(world: &World) -> String {
    world.folder.at("c/inventory.json")
}

fn remove_project(world: &World, name: &str) {
    std::fs::remove_file(world.folder.at(&format!("c/projects/{name}.json"))).expect("removed");
}

async fn entry_line(term: &Term) {
    term.shows(&format!("{ADD_EVERY}\n")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_opens_each_whatever_the_environment_names_and_says_the_one_entry_once() {
    let world = world_of(false);
    let mut env = environment(&world);
    env.insert("KSPROXY_PROJECT".into(), "ops".into());
    let run = every(&env, all(), plain());
    entry_line(&run).await;
    for name in [None, Some("shop"), Some("ops")] {
        let session = session_of(&world, name).expect("a session");
        assert_eq!(session.get("project").and_then(Value::as_str), name);
    }
    let (out, err) = (run.out.text(), run.err.text());
    assert_eq!(own_lines(&out), [ADD_EVERY]);
    assert_eq!(own_lines(&err), Vec::<&str>::new());
    // The sessions of the projects print no hint of their own.
    assert_eq!(out.matches("mcp-template").count(), 1);
    // It comes after the lines of every project.
    let lines = lines_of(&out);
    let at = lines.iter().position(|l| *l == ADD_EVERY).expect("the line");
    for name in ["default", "shop", "ops"] {
        let last = lines.iter().rposition(|l| {
            (l.starts_with(&tag(name)) && l.contains("Leave this running"))
                || words_of(l).is_some_and(|w| w.starts_with(&["--", name, "READY"]))
        });
        assert!(last.is_some_and(|last| last < at), "{name}: {out}");
    }
    // The files of a session name their own project only.
    for name in ["mcp.json", "AGENT.md"] {
        let file = std::fs::read_to_string(world.state(&format!("p/shop/session/{name}"))).expect("the file");
        assert!(!file.contains("--all-projects"), "{name}");
    }
    assert_eq!(run.stop().await.0, Ok(0));
    for name in [None, Some("shop"), Some("ops")] {
        assert_stopped(&world, name);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_with_one_project_names_it_and_says_the_hint() {
    let world = world_of(false);
    std::fs::remove_file(default_file(&world)).expect("removed");
    remove_project(&world, "ops");
    let env = environment(&world);
    let run = launch_many(&env, &[Some("shop")], true, all(), plain(), with_echo);
    entry_line(&run).await;
    run.signals.send(Signal::Terminate);
    let (code, out, err) = run.ended().await;
    assert_eq!(code, Ok(0));
    assert!(!err.contains("can change the inventory"), "{err}");
    let both = format!("{out}{err}");
    for line in lines_of(&both) {
        let w: Vec<&str> = words(line).collect();
        assert!(
            line.starts_with("[shop] ")
                || line == ADD_EVERY
                || words_of(line).is_some_and(|w| w[1] == "shop" || w[1].starts_with("shop/"))
                || is_table_line(line)
                    && w.get(2)
                        .is_none_or(|name| w[0] == "KIND" || name.starts_with("shop/") || w[1].starts_with("target")),
            "{line:?}"
        );
    }
    assert!(!logged(&both, "--", "shop", "READY").is_empty(), "{both}");
    assert!(
        lines_of(&out)
            .iter()
            .any(|l| l.starts_with("[shop] Leave this running")),
        "{out}"
    );
    assert_eq!(out.matches("--all-projects").count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_says_the_one_entry_once_and_one_project_does_not() {
    let world = world_of(false);
    let env = environment(&world);
    let run = many(&env, &["shop", "ops"], all(), plain());
    entry_line(&run).await;
    let (code, out, _) = run.stop().await;
    assert_eq!(code, Ok(0));
    assert_eq!(own_lines(&out), [ADD_EVERY]);
    let one = many(&env, &["shop"], all(), plain());
    one.shows("Leave this running").await;
    let (code, out, _) = one.stop().await;
    assert_eq!(code, Ok(0));
    assert!(!out.contains("--all-projects"), "{out}");
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_skips_a_project_that_runs_and_loads_nothing_of_it() {
    let world = world_of(false);
    // Not valid: it is not loaded.
    project(&world, "ops", &json!({"ssh": [{"name": "web1"}]}));
    let file = running_elsewhere(&world, Some("ops"));
    let before = std::fs::read_to_string(&file).expect("the session");
    let run = every(&environment(&world), all(), Shape::default());
    entry_line(&run).await;
    let (out, err) = (run.out.text(), run.err.text());
    assert!(err.starts_with(&format!("{}\n", skipped("ops"))), "{err}");
    assert!(!err.contains("can change the inventory"), "{err}");
    assert_eq!(lines_with(&err, "ops"), [skipped("ops")]);
    assert_eq!(own_lines(&out), [ADD_EVERY]);
    assert_eq!(
        run.stop().await.0,
        Ok(0),
        "a project that was skipped does not change the exit code"
    );
    assert_eq!(std::fs::read_to_string(&file).expect("the session"), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_inventory_of_a_running_project_that_is_not_json_still_protects_the_others() {
    let world = world_of(false);
    let file = world.folder.at("c/projects/ops.json");
    std::fs::write(&file, "{ not JSON").expect("written");
    running_elsewhere(&world, Some("ops"));
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("a port")
        .local_addr()
        .expect("its address")
        .port();
    let kubeconfig = world.folder.at("kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("written");
    let mut shop = inventory_of(&world, "shop", false);
    shop["kubernetes"] = json!([{"name": "lab", "kubeconfig": kubeconfig, "proxyPort": port, "allow": ["get ..."]}]);
    project(&world, "shop", &shop);
    let env = environment(&world);
    // What start skips of shop: the last run only, as the log goes on from run to run.
    let skipped_of = || -> Vec<String> {
        let log = std::fs::read_to_string(world.state("p/shop/logs/audit.log")).expect("the log");
        let mut all: Vec<String> = log
            .lines()
            .filter_map(|line| js::parse(line).ok())
            .filter(|entry| entry["event"] == "target_skipped")
            .map(|entry| format!("{} {}", js::to_text(&entry["target"]), js::to_text(&entry["message"])))
            .collect();
        all.split_off(all.len().saturating_sub(2))
    };
    let names = || -> Vec<String> {
        let session = session_of(&world, Some("shop")).expect("a session");
        session["targets"]
            .as_array()
            .expect("targets")
            .iter()
            .map(|t| js::to_text(&t["name"]))
            .collect()
    };
    let protects = [
        format!("lab cannot read {file} to check its ports"),
        format!("infra cannot read {file} to protect the files it names"),
    ];
    let run = every(&env, all(), plain());
    entry_line(&run).await;
    assert_eq!(lines_with(&run.err.text(), "ops"), [skipped("ops")]);
    assert_eq!(skipped_of(), protects);
    assert_eq!(names(), ["web1"], "the ssh target opens");
    assert_eq!(run.stop().await.0, Ok(0));
    // The same protection as in a list that does not name ops.
    let list = many(&env, &["default", "shop"], all(), plain());
    entry_line(&list).await;
    assert_eq!(skipped_of(), protects);
    assert_eq!(names(), ["web1"]);
    assert_eq!(list.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_with_every_project_running_opens_nothing() {
    let world = world_of(false);
    for name in [None, Some("shop"), Some("ops")] {
        running_elsewhere(&world, name);
    }
    let (code, out, err) = every(&environment(&world), all(), Shape::default()).ended().await;
    assert_eq!(code, Ok(1));
    let wanted = [
        skipped("default"),
        skipped("ops"),
        skipped("shop"),
        "every project is already running".into(),
    ];
    assert_eq!(lines_of(&err), wanted);
    assert_eq!(out, "");
    for name in [None, Some("shop"), Some("ops")] {
        assert!(!exists(&format!("{}/s", state_of(&world, name))));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_with_a_wrong_inventory_says_its_project_and_opens_nothing() {
    let world = world_of(false);
    running_elsewhere(&world, Some("shop"));
    project(&world, "ops", &json!({"ssh": [{"name": "web1"}]}));
    let env = environment(&world);
    let (code, _, err) = many(&env, &["default", "ops"], all(), plain()).ended().await;
    assert_eq!(code, Ok(1));
    let wrong = lines_of(&err);
    assert!(
        wrong.len() == 1 && wrong[0].contains("ssh") && wrong[0].contains("host"),
        "{err}"
    );
    let wrong = wrong[0].to_owned();
    let (code, out, err) = every(&env, all(), plain()).ended().await;
    assert_eq!(code, Ok(1));
    assert_eq!(lines_of(&err), [skipped("shop"), format!("[ops] {wrong}")]);
    assert_eq!(out, "");
    for name in [None, Some("ops")] {
        assert!(!exists(&format!("{}/s", state_of(&world, name))));
    }
    // The default inventory has its name too, and is the first that is looked at.
    std::fs::write(default_file(&world), js::stringify(&json!({"ssh": [{"name": "web1"}]}))).expect("written");
    let (code, _, err) = every(&env, all(), plain()).ended().await;
    assert_eq!(code, Ok(1));
    assert_eq!(lines_of(&err), [skipped("shop"), format!("[default] {wrong}")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_needs_all_without_a_terminal_also_with_one_left() {
    let world = world_of(false);
    let env = environment(&world);
    let needs = "several projects need --all when not running in a terminal";
    let (code, _, err) = every(&env, StartOptions::default(), plain()).ended().await;
    assert_eq!((code, lines_of(&err)), (Ok(1), vec![needs]));
    for name in [None, Some("shop")] {
        running_elsewhere(&world, name);
    }
    let (code, _, err) = every(&env, StartOptions::default(), plain()).ended().await;
    assert_eq!(code, Ok(1));
    assert_eq!(lines_of(&err), [&skipped("default"), &skipped("shop"), needs]);
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_leaves_out_a_project_with_no_target_before_anything_opens() {
    let world = world_of(false);
    let gone = world.folder.at("gone.pem");
    project(&world, "ops", &json!({"ssh": [], "extraCaFiles": [gone]}));
    let env = environment(&world);
    let run = every(&env, all(), plain());
    entry_line(&run).await;
    let err = run.err.text();
    assert!(err.starts_with(&format!("{}\n", left_out("ops"))), "{err}");
    assert_eq!(lines_with(&err, "ops"), [left_out("ops")]);
    assert!(!exists(&world.state("p/ops")), "nothing is made for ops");
    assert_eq!(run.stop().await.0, Ok(0));
    // With a list the same project stops the start.
    project(&world, "ops", &json!({"ssh": []}));
    let (code, out, err) = many(&env, &["shop", "ops"], all(), plain()).ended().await;
    assert_eq!(code, Ok(1));
    assert_eq!(lines_with(&err, "ops"), ["[ops] nothing selected"]);
    has_log(&err, "--", "shop", "CLOSING", "another project stopped");
    assert!(!out.contains("--all-projects"), "{out}");
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_leaves_out_a_project_whose_only_target_cannot_open() {
    let (world, env) = without_ops();
    let run = every(&env, all(), Shape::default());
    entry_line(&run).await;
    run.until("the left out line", |term| term.err.text().contains(&left_out("ops")))
        .await;
    let err = run.err.text();
    has_row(&err, "ssh", "OPENING", "ops/web1", "");
    has_row(&err, "ssh", "SKIPPED", "ops/web1", "ssh exited with code 255");
    assert_eq!(
        lines_with(&err, "ops"),
        ["[ops] nothing could be opened".to_owned(), left_out("ops")]
    );
    assert_nothing_left(&world, "ops");
    assert_eq!(own_lines(&run.out.text()), [ADD_EVERY]);
    let answer = call(
        &env,
        Some("shop"),
        "ssh_exec",
        json!({"server": "web1", "command": "cat /dev/null"}),
    )
    .await;
    assert!(!answer.is_error, "{}", answer.text);
    // ops can be started by itself while this start runs.
    let mut reachable = env.clone();
    reachable.remove("KSPROXY_FAKE_FAIL");
    let alone = many(&reachable, &["ops"], all(), plain());
    alone.shows("Leave this running").await;
    assert_eq!(alone.stop().await.0, Ok(0));
    assert!(!run.err.text().contains("CLOSING"), "the others stayed up");
    assert_eq!(
        run.stop().await.0,
        Ok(0),
        "a project that was left out does not change the exit code"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_with_nothing_to_open_anywhere_says_so() {
    let (world, env) = without_ops();
    std::fs::remove_file(default_file(&world)).expect("removed");
    let none = async || {
        let projects = [Some("ops"), Some("shop")];
        let (code, out, err) = launch_many(&env, &projects, true, all(), Shape::default(), with_echo)
            .ended()
            .await;
        assert_eq!((code, out.as_str()), (Ok(1), ""));
        err
    };
    for who in ["shop", "ops"] {
        project(&world, who, &json!({}));
    }
    assert_eq!(
        lines_of(&none().await),
        [left_out("ops"), left_out("shop"), NOTHING.into()]
    );
    assert!(!exists(&world.state("p")), "nothing was made");
    for who in ["shop", "ops"] {
        project(
            &world,
            who,
            &json!({"ssh": [{"name": "web1", "host": "web1.ops.example", "allow": ["uptime"]}]}),
        );
    }
    let err = none().await;
    let lines = lines_of(&err);
    assert_eq!(lines.last(), Some(&NOTHING), "{err}");
    assert!(!err.contains("can change the inventory"), "{err}");
    for who in ["shop", "ops"] {
        assert_eq!(lines.iter().filter(|l| **l == left_out(who)).count(), 1, "{err}");
        assert_nothing_left(&world, who);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_once_every_one_left_is_ready_one_that_ends_stops_all() {
    let (_world, env) = without_ops();
    let run = every(&env, all(), plain());
    entry_line(&run).await;
    assert!(run.err.text().contains(&left_out("ops")));
    run.out.closed.store(true, std::sync::atomic::Ordering::SeqCst);
    call(
        &env,
        Some("shop"),
        "ssh_exec",
        json!({"server": "web1", "command": "cat /dev/null"}),
    )
    .await;
    let (code, _, err) = run.ended().await;
    assert_eq!(code, Ok(1));
    has_log(&err, "--", "shop", "CLOSING", "output closed");
    has_log(&err, "--", "default", "CLOSING", "output closed");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_that_fails_after_a_target_opened_stops_all() {
    let world = world_of(false);
    let run = every(&environment(&world), all(), plain());
    // A folder that is not empty where mcp.json goes: the targets open, then the session folder cannot be written.
    let blocked = world.state("p/ops/session/mcp.json/x");
    run.err.on_write(Box::new(move |text, _| {
        let up = |line: &str| {
            let w: Vec<&str> = words(line).collect();
            w.len() > 2 && w[1] == "UP" && w[2].starts_with("ops/")
        };
        if text.lines().any(up) {
            std::fs::create_dir_all(&blocked).expect("the folder");
        }
        Ok(())
    }));
    let (code, out, err) = run.ended().await;
    assert_eq!(code, Ok(1));
    assert!(
        logged(&err, "--", "ops", "CLOSING")
            .iter()
            .any(|l| l.contains(" error: E")),
        "{err}"
    );
    has_log(&err, "--", "shop", "CLOSING", "another project stopped");
    assert!(!err.contains("left out"), "{err}");
    assert!(!out.contains(ADD_EVERY), "{out}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_rejects_before_any_target_opened_is_left_out() {
    let world = world_of(false);
    ksp_base::paths::ensure_dir(&world.state("p")).expect("the folder");
    std::fs::write(world.state("p/ops"), "").expect("written");
    let env = environment(&world);
    let run = every(&env, all(), plain());
    entry_line(&run).await;
    let err = run.err.text();
    let own = lines_with(&err, "ops");
    // Which error of the system it is, is for start itself.
    assert!(
        own.len() == 2 && own[0].starts_with("[ops] ksproxy: E") && own[1] == left_out("ops"),
        "{err}"
    );
    assert!(!err.contains("CLOSING"), "{err}");
    assert_eq!(run.stop().await.0, Ok(0));
    // In a list its error stops the others.
    let (code, _, err) = many(&env, &["shop", "ops"], all(), plain()).ended().await;
    assert_eq!(code, Ok(1));
    assert!(err.lines().any(|l| l.starts_with("[ops] ksproxy: E")), "{err}");
    has_log(&err, "--", "shop", "CLOSING", "another project stopped");
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_picks_once_for_each_leaves_out_one_with_nothing_and_stops_when_cancelled() {
    let world = world_of(false);
    let env = environment(&world);
    let projects = [None, Some("ops"), Some("shop")];
    // default has one kind, so one question: nothing. ops: ssh, then nothing. shop: local, then infra.
    let none: &[usize] = &[];
    let picker = Scripted::new(&[Some(none), Some(&[0]), Some(none), Some(&[1]), Some(&[0])]);
    let run = picking(&env, &projects, true, &picker);
    run.shows("Leave this running").await;
    entry_line(&run).await;
    let wanted = [
        "[default] Which ssh targets?",
        "[ops] Which kinds of proxy?",
        "[ops] Which ssh targets?",
        "[shop] Which kinds of proxy?",
        "[shop] Which local targets?",
    ];
    assert_eq!(picker.titles(), wanted);
    let err = run.err.text();
    assert!(
        err.starts_with(&format!("{}\n{}\n", left_out("default"), left_out("ops"))),
        "{err}"
    );
    let session = session_of(&world, Some("shop")).expect("a session");
    let names: Vec<String> = session["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .map(|t| js::to_text(&t["name"]))
        .collect();
    assert_eq!(names, ["infra"]);
    assert!(!exists(&world.state("p/ops")));
    let (code, out, _) = run.stop().await;
    assert_eq!(code, Ok(0));
    assert_eq!(out.matches("--all-projects").count(), 1, "one project opened");

    let picker = Scripted::new(&[Some(none), Some(none), Some(none)]);
    let (code, _, err) = picking(&env, &projects, true, &picker).ended().await;
    assert_eq!(code, Ok(1));
    assert_eq!(
        lines_of(&err),
        [left_out("default"), left_out("ops"), left_out("shop"), NOTHING.into()]
    );

    // A cancelled picker: no other project is asked about.
    let picker = Scripted::new(&[Some(&[0]), None]);
    let (code, _, err) = picking(&env, &projects, true, &picker).ended().await;
    assert_eq!(code, Ok(1));
    assert_eq!(lines_of(&err), ["[ops] nothing selected"]);
    assert_eq!(
        picker.titles(),
        ["[default] Which ssh targets?", "[ops] Which kinds of proxy?"]
    );
}

// Picks the first entry each time; at the questions about shop, ops is started by another program.
struct Meanwhile(String);

impl Picker for Meanwhile {
    fn pick<'a>(&'a self, title: &'a str, _: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>> {
        if title.starts_with("[shop]") && !exists(&self.0) {
            let folder = self.0.rsplit_once('/').expect("a folder").0;
            ksp_base::paths::ensure_dir(folder).expect("the folder");
            let session = json!({"version": 1, "pid": std::process::id(), "targets": []});
            std::fs::write(&self.0, js::stringify(&session)).expect("written");
        }
        Box::pin(async { Ok(Some(vec![0])) })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_that_another_start_opened_meanwhile_is_left_out() {
    let world = world_of(false);
    let env = environment(&world);
    let file = session_file(&world, Some("ops"));
    let picker = Arc::new(Meanwhile(file.clone()));
    let projects = [None, Some("ops"), Some("shop")];
    let run = launch_many(
        &env,
        &projects,
        true,
        StartOptions::default(),
        plain(),
        move |host, env| {
            with_echo(host, env);
            host.hooks.picker = Some(picker);
        },
    );
    entry_line(&run).await;
    let running = format!(
        "[ops] a session is already running (pid {}); stop it with Ctrl-C in its terminal",
        std::process::id()
    );
    assert_eq!(lines_with(&run.err.text(), "ops"), [running, left_out("ops")]);
    assert_eq!(run.stop().await.0, Ok(0));
    assert!(exists(&file), "the session of the other start is left");
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(pid, 0) == 0 }
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_while_one_project_still_opens_ends_every_one_with_0() {
    let world = world_of(false);
    std::fs::remove_file(default_file(&world)).expect("removed");
    let (wait, pids) = (world.folder.at("ssh-waits"), world.folder.at("pids"));
    std::fs::write(&wait, "").expect("written");
    let mut env = environment(&world);
    env.insert("KSPROXY_FAKE_MASTERWAIT".into(), wait.clone());
    env.insert("KSPROXY_FAKE_PIDLOG".into(), pids.clone());
    project(
        &world,
        "shop",
        &json!({"local": inventory_of(&world, "shop", false)["local"]}),
    );
    project(
        &world,
        "ops",
        &json!({"ssh": [{"name": "web1", "host": "web1.ops.example", "allow": ["uptime"]}]}),
    );
    let run = launch_many(
        &env,
        &[Some("ops"), Some("shop")],
        true,
        all(),
        Shape::default(),
        with_echo,
    );
    // shop has its session; its last lines wait until ops has opened too.
    run.until("shop and the waiting ssh", |_| {
        exists(&session_file(&world, Some("shop"))) && std::fs::read_to_string(&pids).is_ok_and(|p| p.ends_with('\n'))
    })
    .await;
    let pid: i32 = std::fs::read_to_string(&pids)
        .expect("the pids")
        .lines()
        .next()
        .expect("one")
        .parse()
        .expect("a pid");
    assert!(alive(pid), "ops is still opening");
    run.signals.send(Signal::Interrupt);
    std::fs::remove_file(&wait).expect("removed");
    let (code, out, err) = run.ended().await;
    assert_eq!(code, Ok(0));
    for name in ["shop", "ops"] {
        has_log(&err, "--", name, "CLOSING", "Ctrl-C");
    }
    assert!(!err.contains("left out"), "{err}");
    assert!(own_lines(&out).is_empty(), "no line for one entry: {out}");
    assert_stopped(&world, Some("shop"));
    assert_nothing_left(&world, "ops");
    let started = std::time::Instant::now();
    while alive(pid) {
        assert!(started.elapsed().as_secs() < 30, "the ssh of ops ends");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_name_column_is_as_wide_as_the_longest_chosen_target_of_the_projects_that_start() {
    let world = world_of(false);
    // Each project has a local target with a name of 20 characters beside web1 and infra.
    let long = "a-name-of-20-letters";
    for who in ["shop", "ops"] {
        let mut inventory = inventory_of(&world, who, false);
        let mut more = inventory["local"][0].clone();
        more["name"] = long.into();
        inventory["local"].as_array_mut().expect("a list").push(more);
        project(&world, who, &inventory);
    }
    let env = environment(&world);
    let projects = [None, Some("ops"), Some("shop")];
    // The width that every log line of a run has, from the place of the status: 18 characters stand beside the name.
    let width_of = async |run: Term| -> usize {
        run.shows(" READY ").await;
        let (code, out, err) = run.stop().await;
        assert_eq!(code, Ok(0));
        let lines: Vec<&str> = out
            .lines()
            .chain(err.lines())
            .filter(|l| words_of(l).is_some())
            .collect();
        assert!(lines.len() >= 3, "{lines:?}");
        let widths: std::collections::BTreeSet<usize> = lines
            .iter()
            .map(|line| {
                let at = ["OPENING", "UP", "WARN", "READY", "CLOSING", "CLOSED"]
                    .iter()
                    .filter_map(|status| {
                        line.find(&format!(" {status} ")).or_else(|| {
                            line.ends_with(&format!(" {status}"))
                                .then(|| line.len() - status.len() - 1)
                        })
                    })
                    .min()
                    .expect("a status");
                // The column of the id is no part of it.
                let id = if line.as_bytes()[2] == b':' { 0 } else { 10 };
                at + 1 - 18 - id
            })
            .collect();
        assert_eq!(widths.len(), 1, "{widths:?}\n{lines:?}");
        let width = *widths.first().expect("one");
        let header = err
            .lines()
            .find(|l| l.starts_with("KIND  STATUS   NAME"))
            .expect("the header");
        let name = &header["KIND  STATUS   ".len()..];
        let end = name
            .find("DESCRIPTION")
            .or_else(|| name.find("ALLOWED"))
            .expect("a column");
        // A log line has at least 10 characters for the name; the table is as wide as its longest name.
        if width > 10 {
            assert_eq!(end - 2, width, "{err}");
        } else {
            assert!(end - 2 <= 10, "{err}");
        }
        width
    };
    let flags = |kind: &str, name: &str| StartOptions {
        named: Named {
            kinds: BTreeMap::from([(kind.to_owned(), vec![name.to_owned()])]),
            ports: None,
        },
        ..StartOptions::default()
    };
    let picked = |answers: &[&[usize]]| {
        let answers: Vec<Option<&[usize]>> = answers.iter().map(|a| Some(*a)).collect();
        picking(&env, &projects, true, &Scripted::new(&answers))
    };
    assert_eq!(
        width_of(many(&env, &["shop", "ops"], all(), plain())).await,
        format!("shop/{long}").len()
    );
    // One project: start sets the names itself.
    let mut ops = env.clone();
    ops.insert("KSPROXY_PROJECT".into(), "ops".into());
    assert_eq!(
        width_of(term::launch(&ops, flags("local", long), plain(), with_echo)).await,
        long.len()
    );
    assert_eq!(
        width_of(term::launch(&ops, flags("ssh", "web1"), plain(), with_echo)).await,
        10
    );
    // The picker: default/web1 is left out as nothing is picked, and web1 alone is picked of ops and of shop.
    assert_eq!(width_of(picked(&[&[], &[0], &[0], &[0], &[0]])).await, 10);
    assert_eq!(
        width_of(picked(&[&[], &[1], &[1], &[1], &[0]])).await,
        format!("ops/{long}").len()
    );
    // A project that runs already does not count, with --all: only default/web1 is left.
    for who in ["shop", "ops"] {
        running_elsewhere(&world, Some(who));
    }
    assert_eq!(width_of(every(&env, all(), plain())).await, "default/web1".len());
}
